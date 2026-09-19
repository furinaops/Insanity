# The Insanity Programming Language

**Version:** 0.1.0  
**Paradigm:** Compiled, statically typed, low-level, imperative  
**Memory management:** Manual (no garbage collector, no reference counting, no runtime)  
**Backend:** LLVM 22 via inkwell  
**Frontend:** Rust, LALRPOP (LALR(1) parser), Logos (lexer)  
**Output:** Native AOT executables  
**License:** Proprietary  

---

> **UPDATE:** This README still documents the **v1 MVP** spec of Insanity. The
> codebase has since grown well beyond it: user-defined `fun` functions with
> parameters/returns/`return`, `struct`, pointers (`*T`, `*volatile T`), arrays,
> the full integer family (`i8`–`i64`, `u8`–`u64`, `usize`), `while`/`loop`,
> `use` library imports, `asm`, `sizeof`, attributes, hex literals, string
> escape sequences, and freestanding `--freestanding` `_start` kernel builds
> (an x86-64 kernel under `kernel/`). Every section that no longer matches the
> code is flagged below with an inline marker reading **UPDATE:**. For the
> current reality see `docs/KERNEL.md`, `docs/LIBS.md`, `docs/v2_PLAN.md`, and
> the compiler sources in `compiler/src/`.

## Table of Contents

1. [Overview](#1-overview)
2. [Philosophy and Design Goals](#2-philosophy-and-design-goals)
3. [Language Specification](#3-language-specification)
   - 3.1 [Lexical Structure](#31-lexical-structure)
   - 3.2 [Syntax Grammar](#32-syntax-grammar)
   - 3.3 [Type System](#33-type-system)
   - 3.4 [Variables and Storage Classes](#34-variables-and-storage-classes)
   - 3.5 [Expressions and Operators](#35-expressions-and-operators)
   - 3.6 [Statements](#36-statements)
   - 3.7 [Memory Management](#37-memory-management)
   - 3.8 [The Bang Operator](#38-the-bang-operator)
   - 3.9 [Program Structure and Scoping](#39-program-structure-and-scoping)
4. [Compiler Architecture](#4-compiler-architecture)
   - 4.1 [Pipeline Overview](#41-pipeline-overview)
   - 4.2 [Phase 1: Lexing](#42-phase-1-lexing)
   - 4.3 [Phase 2: Parsing](#43-phase-2-parsing)
   - 4.4 [Phase 3: Semantic Analysis](#44-phase-3-semantic-analysis)
   - 4.5 [Phase 4: Code Generation](#45-phase-4-code-generation)
   - 4.6 [Phase 5: Linking](#46-phase-5-linking)
5. [The Compiler CLI](#5-the-compiler-cli)
   - 5.1 [Usage](#51-usage)
   - 5.2 [Environment Variables](#52-environment-variables)
   - 5.3 [std/ Path Resolution](#53-std-path-resolution)
6. [Standard Library](#6-standard-library)
   - 6.1 [I/O Library (std/io)](#61-io-library-stdio)
   - 6.2 [Memory Library (std/mem)](#62-memory-library-stdmem)
7. [Examples](#7-examples)
   - 7.1 [Hello World](#71-hello-world)
   - 7.2 [Integer Arithmetic](#72-integer-arithmetic)
   - 7.3 [Memory Allocation and Freeing](#73-memory-allocation-and-freeing)
   - 7.4 [Control Flow](#74-control-flow)
   - 7.5 [Composite Program](#75-composite-program)
8. [Compiler Internals](#8-compiler-internals)
   - 8.1 [AST Reference](#81-ast-reference)
   - 8.2 [LLVM IR Generation Patterns](#82-llvm-ir-generation-patterns)
   - 8.3 [Diagnostic System](#83-diagnostic-system)
   - 8.4 [Symbol Table](#84-symbol-table)
9. [Building from Source](#9-building-from-source)
   - 9.1 [Prerequisites](#91-prerequisites)
   - 9.2 [Build Instructions](#92-build-instructions)
   - 9.3 [Verification](#93-verification)
 10. [Project Structure](#10-project-structure)
 11. [Roadmap](#11-roadmap)
 12. [Design Decisions and Deviations](#12-design-decisions-and-deviations)
 13. [Future Work](#13-future-work)
 14. [Documentation](#14-documentation)
 15. [Why Insanity Has No Custom IR](#15-why-insanity-has-no-custom-ir)

---

## 1. Overview

Insanity is a compiled systems programming language designed for bare-metal control over the machine with the most minimal syntax possible. It compiles directly to native machine code via the LLVM compiler infrastructure, giving the programmer C-level performance with a cleaner, more readable syntax.

Every byte of memory is under the programmer's control — there is no runtime, no garbage collector (GC), no reference counting, and no hidden allocation. The language is intentionally minimal: it has fewer keywords and rules than most production languages, making it possible to learn the entire language in an afternoon.

### Key Characteristics

| Property | Value |
|----------|-------|
| Compilation | Ahead-of-time (AOT) native compilation |
| Type system | Static, nominative, non-polymorphic |
| Memory model | Manual, `malloc`/`free` via LLVM IR |
| Runtime | Zero — no VM, no GC, no startup code |
| Linking | Position-dependent (`-no-pie`) via system `cc` |
| File extension | `.insanity` |
| Keyword count | 14 keywords (ini, set, var, type, static, dynamic, mem, alloc, free, if, else, print, true, false) |

> **UPDATE:** Now 25 keywords. `ini`, `set`, `var`, `type`, `static`, `dynamic`, `mem`, `alloc`, `free`, `if`, `else`, `print`, `true`, `false` plus `fun`, `return`, `asm`, `while`, `loop`, `volatile`, `break`, `struct`, `use`, `as`, `with`, `sizeof` (see `compiler/src/lexer.rs`, `compiler/src/parser.lalrpop`). Hex literals (`0x…`) and string escape sequences are also supported.

### Influences

- **C** — manual memory management, no hidden allocation, direct compilation to native code, `malloc`/`free` semantics
- **Python** — clean, readable syntax with minimal punctuation; the `print` statement is directly inspired by Python
- **C++** — curly-brace block syntax, semicolon-terminated statements, operator precedence hierarchy
- **Rust** — compiler implementation language; inspiration for the `set` keyword for variable declaration

---

## 2. Philosophy and Design Goals

### Core Principles

1. **No hidden costs** — What you write is what the machine executes. No runtime startup code, no garbage collector pauses, no reference counting overhead, no hidden allocations. The generated code maps directly to your source.

2. **Minimal syntax** — The language has only 14 keywords. There is no syntactic sugar, no operator overloading, no generics, no lambdas, no closures, no exceptions. Every syntactic element is visible and explicit.

3. **Static typing, no type inference** — All types must be explicitly declared at variable definition sites. There is no `auto`, no `var`, no type deduction. The compiler checks all types at compile time. No dynamic dispatch, no type confusion, no runtime type errors.

4. **Explicit over implicit** — Memory allocation, deallocation, and variable scoping are always visible in the source code. A `mem alloc` or `mem free` statement is always present where heap operations occur. There is no RAII, no destructors, no drop traits.

5. **Single-pass compilation** — The compiler is designed to be simple and fast. The entire pipeline — lexing, parsing, semantic analysis, and code generation — is a series of linear traversals with no complex intermediate representations.

> **UPDATE:** Stale regarding optimization. The front-end is single-pass, but the backend emits LLVM IR (via inkwell) and, at `--opt 1/2/3`, runs LLVM's standard pass pipeline over that IR before machine-code emission. At the default `--opt 0` the claim holds exactly (raw lowering, no module-level optimization). See §4.5 "Optimization Pipeline (`--opt`)".

6. **No preprocessor** — There is no macro system, no `#include`, no conditional compilation, no preprocessor directives. The language is self-contained.

7. **One program, one function** — Every program has exactly one function: `ini main()`. There are no user-defined functions, no function calls, no return values (beyond the implicit `main` return to the OS).

> **UPDATE:** Obsolete. Multi-function programs are now fully supported: `fun name(params): ret { }` with `return`, plus an optional `fun main(): int` (its `return` value becomes the process exit code — verified with `return 42` → status 42) and `fun _start()` for freestanding kernels. `ini main()` is kept as legacy sugar. See `compiler/src/parser.lalrpop` and `compiler/src/codegen.rs`. This also invalidates the "no function calls / no return values" claim here and in §12.

### Why "Insanity"?

The name reflects the approach: manual memory management in a modern language might seem insane, but it gives predictable performance and complete control. The language provides the guardrails of static typing and clean syntax while leaving the programmer fully responsible for memory lifetimes — a deliberate trade-off of convenience for control.

---

## 3. Language Specification

### 3.1 Lexical Structure

#### Character Set

Source files are UTF-8 encoded. Only ASCII characters are semantically significant. Non-ASCII characters in string literals are preserved verbatim.

#### Comments

```ini
// Single-line comment (C++ style)
```

Comments begin with `//` and extend to the end of the current line. Block comments (`/* */`) and doc comments (`///`) are not supported.

#### Whitespace and Token Separation

Whitespace (spaces, tabs, newlines, carriage returns) separates tokens and is otherwise ignored. Insanity is not whitespace-sensitive — indentation has no semantic meaning.

#### Keywords

The following identifiers are reserved keywords and cannot be used as variable names:

```
ini     set     var     type    static  dynamic
mem     alloc   free    if      else    print
true    false
```

> **UPDATE:** Stale keyword list. The current lexer reserves 25 keywords: the 14 above plus `fun return asm while loop volatile break struct use as with sizeof` (and the `#`/`.` tokens). `true`/`false` are parsed as boolean *literals*, not keywords. See `compiler/src/lexer.rs`.

#### Literals

| Kind | Pattern | Examples | Storage |
|------|---------|----------|---------|
| Integer | `[0-9]+` | `42`, `0`, `65535` | i32 (signed 32-bit) in the compiler; parsed as i64 internally |
| Float | `[0-9]+\.[0-9]+` | `3.14`, `0.5`, `100.0` | f64 (IEEE 754 double precision) |
| Boolean | `true` | `false` | Stored as i32 (0 or 1) |
| String | `"[^"]*"` | `"hello"`, `""` | Pointer to null-terminated global constant |

> **UPDATE:** Literals have grown: hex integer literals (`0x…` → i64) are accepted, and string literals are now **unescaped** (`\n`, `\t`, etc. — see `unescape_string` in `compiler/src/lexer.rs`), so the "escape sequences are not processed" claim below is wrong.

**String literals:** Escape sequences are not processed. The bytes between the opening and closing `"` are stored verbatim. To include a newline, embed a literal newline character inside the string:

```ini
set s: str = "first line
second line";
```

#### Identifiers

```
identifier = [a-zA-Z_][a-zA-Z0-9_]*
```

Identifiers are used for variable names. They are case-sensitive. Reserved keywords cannot be used as identifiers.

#### Operators and Punctuation

| Token | Characters | Description |
|-------|-----------|-------------|
| `<<` | `<<` | Left shift / memory target delimiter |
| `>>` | `>>` | Right shift / memory size delimiter |
| `!` | `!` | Bang (priority operator) |
| `=` | `=` | Assignment |
| `:` | `:` | Type annotation separator |
| `;` | `;` | Statement terminator |
| `,` | `,` | Comma (argument separator) |
| `(` `)` | `(` `)` | Parentheses (grouping, parameter lists) |
| `{` `}` | `{` `}` | Curly braces (blocks) |
| `[` `]` | `[` `]` | Square brackets (currently unused; reserved) |
| `==` | `==` | Equality comparison |
| `!=` | `!=` | Inequality comparison |
| `<` | `<` | Less than |
| `>` | `>` | Greater than |
| `<=` | `<=` | Less than or equal |
| `>=` | `>=` | Greater than or equal |
| `+` | `+` | Addition |
| `-` | `-` | Subtraction / unary negation |
| `*` | `*` | Multiplication |
| `/` | `/` | Division |
| `&&` | `&&` | Logical AND |
| `\|\|` | `\|\|` | Logical OR |

### 3.2 Syntax Grammar

The syntax is formally defined as a context-free LALR(1) grammar in the file `compiler/src/parser.lalrpop`. Below is a human-readable summary.

#### Program

```
program := statement*
```

A program is a sequence of zero or more statements. A valid executable program must contain exactly one `ini main()` function.

#### Statements

```
statement :=
    "ini" identifier "(" ")" block                               // function definition
  | "var" "type" "(" var_kind ")" block                          // variable block
  | "set" identifier ":" type ("=" expression)? ";"              // variable declaration
  | "print" "(" expression ("," expression)* ")" ";"             // print statement
  | "if" expression block                                         // if statement
  | "if" expression block "else" statement                        // if-else statement
  | "mem" "alloc" "<<" identifier ">>" expression mem_size? ";"  // memory allocation
  | "mem" "free" "<<" identifier_list ">>" ";"                   // memory free
  | bangs "mem" "free" "<<" identifier_list ">>" ";"            // priority memory free
  | block                                                         // nested block

block := "{" statement* "}"

var_kind := "static" | "dynamic"

mem_size := identifier  // B, K, M, G (defaults to B on unknown)

bangs := "!" | "!" bangs  // priority count (1-255)

identifier_list :=
    identifier
  | identifier_list "," identifier
```

#### Expressions

```
expression := or_expr

or_expr  := or_expr "||" and_expr | and_expr
and_expr := and_expr "&&" eq_expr  | eq_expr
eq_expr  := eq_expr "==" cmp_expr  | eq_expr "!=" cmp_expr | cmp_expr
cmp_expr := cmp_expr "<" add_expr  | cmp_expr ">" add_expr
          | cmp_expr "<=" add_expr | cmp_expr ">=" add_expr | add_expr
add_expr := add_expr "+" mul_expr  | add_expr "-" mul_expr | mul_expr
mul_expr := mul_expr "*" unary_expr | mul_expr "/" unary_expr | unary_expr
unary_expr := "-" primary_expr | primary_expr
primary_expr :=
    integer_literal
  | float_literal
  | string_literal
  | boolean_literal
  | identifier
  | "(" expression ")"

integer_literal := [0-9]+
float_literal   := [0-9]+\.[0-9]+
string_literal  := "[^"]*"
boolean_literal := "true" | "false"
```

#### Type Annotations

```
type :=
    "int"    // 32-bit signed integer
  | "float"  // 64-bit floating point (double)
  | "str"    // null-terminated string pointer (i8*)
  | "bool"   // boolean (stored as i32)
  | "mem"    // raw memory pointer (i8*)
  | "void"   // no value (for error recovery only)
```

> **UPDATE:** The type grammar is much larger now — full integer family `i8 i16 i32 i64 u8 u16 u32 u64 usize`, `f32 f64`, pointers (`*T`, `*volatile T`), fixed and dynamic arrays (`[...]`), and user `struct` types. See `compiler/src/parser.lalrpop` and `compiler/src/sema.rs`.

#### Priority Rule Syntax

```
priority_statement := bangs statement

Examples:
  !mem free << ptr >>;       // priority 1
  !!mem free << all >>;      // priority 2
  !!!mem free << a, b >>;    // priority 3
```

#### Formal Grammar (LALRPOP)

The authoritative grammar lives in `compiler/src/parser.lalrpop` and is processed by LALRPOP 0.23 into a Rust parser at compile time. The grammar consists of 14 nonterminals, 36 productions, and uses LALR(1) conflict resolution with lane-table parsing.

### 3.3 Type System

Insanity has a static, nominal type system with exactly six types:

#### Primitive Types

| Type name | Description | LLVM type | Size | Alignment |
|-----------|-------------|-----------|------|-----------|
| `int` | Signed 32-bit integer | `i32` | 4 bytes | 4 bytes |
| `float` | Double-precision IEEE 754 | `f64` | 8 bytes | 8 bytes |
| `bool` | Boolean | `i1` (stored as `i32` in memory) | 1 bit / 4 bytes stored | 4 bytes |
| `str` | Pointer to null-terminated char array | `i8*` | 8 bytes (pointer) | 8 bytes |
| `mem` | Opaque memory pointer (void*) | `i8*` | 8 bytes (pointer) | 8 bytes |
| `void` | No value (error/ub only) | `void` | 0 bytes | N/A |

> **UPDATE:** "Exactly six types" is obsolete. The type system now also includes `i8 i16 i32 i64 u8 u16 u32 u64 usize f32`, pointer types `*T` / `*volatile T`, array types, and `struct` types. Primitive types still encode to the same LLVM types shown here. See `compiler/src/parser.lalrpop`, `compiler/src/ast.rs`, and `compiler/src/sema.rs`.

#### Type Constraints

- **`int`**: Holds values in the range [-2^31, 2^31-1]. Can be declared in `static` or `dynamic` blocks, but only `static` makes semantic sense. Arithmetic overflow is two's complement wrapping (no checks).
- **`float`**: Holds IEEE 754 double-precision values. Arithmetic follows IEEE 754 rounding rules.
- **`bool`**: Holds the values `true` (1) or `false` (0). In comparisons, any non-zero value is treated as truthy. Stored as `i32` for ABI compatibility with C `printf`.
- **`str`**: Holds a pointer to a null-terminated string constant in the `.rodata` section of the binary. Strings are immutable. The compiler creates a global constant for each string literal.
- **`mem`**: Holds a pointer to heap-allocated memory. Can only be declared inside `var type(dynamic)` blocks. Initialized to null if no initializer is provided. The underlying memory has no type information — it is an opaque `void*`.
- **`void`**: Cannot be declared as a variable type. Used internally by the compiler for error recovery and as the result type of operations on undefined identifiers.

#### Type Checking Rules

1. **Assignment compatibility**: The type of the initializer expression must exactly match the declared type of the variable. No implicit coercions (except `bool` ↔ `int` in comparisons, which is handled at the IR level).
2. **Condition type**: The condition expression in an `if` statement must evaluate to `bool`.
3. **Print argument types**: All arguments to `print` must be one of `int`, `float`, `str`, or `bool`. `void` expressions are rejected.
4. **Size expression type**: The size expression in `mem alloc` must be `int`.
5. **Type inference**: Types are inferred for the following expressions:
   - Integer literal → `int`
   - Float literal → `float`
   - String literal → `str`
   - Boolean literal → `bool`
   - Identifier → looked up in symbol table
   - Binary operation → result type based on operator and operand types:
     - Arithmetic (`+`, `-`, `*`, `/`): `int` if both operands are `int`; `float` if either is `float`; `str` if either is `str` (future); `void` otherwise
     - Comparison/Logical: `bool` if both operands are valid types; `void` if either is `void`

### 3.4 Variables and Storage Classes

#### Variable Declaration

Variables are declared with the `set` keyword followed by a colon and a type annotation:

```ini
set name: type;
set name: type = initializer;
```

Every variable declaration is a statement and must end with `;`.

#### Storage Classes via `var type()`

Variables are grouped into **storage blocks** using the `var type()` construct:

```ini
var type(static) {
    set x: int;
    set y: float = 3.14;
}

var type(dynamic) {
    set buf: mem;
}
```

**`var type(static)`**: Variables declared in a static block are allocated on the stack. Their size is known at compile time. The compiler emits an `alloca` instruction for each variable at function entry. Valid types in static blocks: `int`, `float`, `bool`, `str`.

**`var type(dynamic)`**: Variables declared in a dynamic block are pointer-typed slots intended to receive heap-allocated memory. Only `mem`-typed variables can be declared in dynamic blocks. The compiler emits an `alloca` for an `i8*` pointer and initializes it to null. Dynamic blocks are the **only** context in which `mem alloc` can target a variable.

#### Scoping

Variables declared in a `var type()` block are scoped to the **enclosing function** (currently always `ini main()`), not to the block itself. The block is purely a grouping construct for the storage class. All `alloca` instructions are placed at the top of the function entry block in the generated LLVM IR, following LLVM convention.

> **UPDATE:** "Currently always `ini main()`" is stale — functions defined with `fun` (and the legacy `ini`) are both supported, and `var type()` blocks scope to whichever function encloses them.

#### Initialization

- **With initializer**: `set x: int = 42;` — the expression is evaluated and stored into the alloca.
- **Without initializer**: `set x: int;` — the alloca is left uninitialized (contains whatever was on the stack).
- **`mem` without initializer**: The pointer is explicitly set to null to prevent use of uninitialized pointers.
- **`str` without initializer**: The pointer is left uninitialized (dangling pointer risk — programmer's responsibility).

#### Restrictions

1. A variable cannot be declared twice in the same scope (duplicate declaration error).
2. A variable used in an expression must be declared before its use (undefined variable error).
3. `mem`-typed variables must be declared in a `dynamic` block (error if declared in `static`).
4. Only `mem`-typed variables can appear in `dynamic` blocks.

### 3.5 Expressions and Operators

#### Operator Precedence and Associativity

| Level | Operators | Associativity | Description |
|-------|-----------|---------------|-------------|
| 7 (highest) | `(...)` | — | Parenthesized grouping |
| 6 | unary `-` | Right (prefix) | Numeric negation |
| 5 | `*` `/` | Left | Multiplication, division |
| 4 | `+` `-` | Left | Addition, subtraction |
| 3 | `<` `>` `<=` `>=` | Left | Relational comparison |
| 2 | `==` `!=` | Left | Equality comparison |
| 1 | `&&` | Left | Logical AND |
| 0 (lowest) | `\|\|` | Left | Logical OR |

#### Operator Semantics

**Arithmetic operators** (`+`, `-`, `*`, `/`):
- Both operands must be `int`. `float` support is reserved for future implementation.
- Division is signed integer division (truncates toward zero).
- Division by zero produces the hardware-specific result (typically a trap signal).

> **UPDATE:** Mixed-width integer arithmetic now exists (e.g. `i8`/`i32` promotions), but has a known correctness bug: operands are **zero-extended**, not sign-extended, in `compile_binary_op` (`compiler/src/codegen.rs:1361`/`:1364`, `build_int_z_extend` — includes the `set x:int=-1; if x<0` mis-evaluation and logical-only `>>`). Float arithmetic (`fadd`/`fsub`/`fmul`/`fdiv`) is still not implemented — float binary operators currently fall through and return the LHS, so "float support reserved" remains accurate for now.

**Relational operators** (`<`, `>`, `<=`, `>=`, `==`, `!=`):
- Both operands must be `int`.
- Result type is `int` (0 or 1), matching C semantics.
- Comparison is signed.

**Logical operators** (`&&`, `||`):
- Both operands are treated as `int` and tested against zero.
- `&&` returns 1 if both operands are non-zero, 0 otherwise.
- `||` returns 1 if either operand is non-zero, 0 otherwise.
- Both operators short-circuit at the LLVM IR level via `br` instructions (controlled by the `and`/`or` IR instructions, which are bitwise — the compiler converts to `i1` first).

#### Literal Expressions

```ini
42            // int literal (i32)
3.14          // float literal (f64)
"hello"       // string literal (i8* pointing to .rodata global)
true          // boolean literal (i32 1)
false         // boolean literal (i32 0)
```

#### Identifier Expressions

An identifier in an expression context evaluates to the current value of the variable. The compiler emits a `load` instruction from the variable's `alloca`.

#### Precedence Examples

```ini
set result: int = 2 + 3 * 4;        // 14 (3*4=12, +2=14)
set result: int = (2 + 3) * 4;      // 20
set result: int = 10 > 5 && 3 < 4;  // 1 (true)
set result: int = -5 + 3;           // -2
```

### 3.6 Statements

#### Function Definition (`ini main()`)

```ini
ini main() {
    // body
}
```

Every program must have exactly one `ini main()` function. This is the program entry point. The compiler generates a `define i32 @main()` LLVM function that always returns 0. The `ini` keyword is a fixed marker — it must be exactly `ini`, and the name must be exactly `main`.

> **UPDATE:** Stale. Programs may now define `fun` functions, `fun main(): int` (return value → exit code, e.g. `return 42` → status 42), and `fun _start()` for freestanding builds (`--freestanding`, no libc). `ini main()` remains supported as legacy syntax. The "always returns 0" claim is only true for bare `ini main()`.

#### Variable Blocks (`var type()`)

```ini
var type(static) {
    set x: int = 1;
    set y: int = 2;
}

var type(dynamic) {
    set buf: mem;
}
```

Groups variable declarations by storage class. The block `{ }` after `var type(...)` may only contain `set` declarations. Any other statement type inside a `var type()` block results in undefined behavior (the parser currently discards non-declaration statements in var blocks).

#### Variable Declaration (`set`)

```ini
set name: type;          // uninitialized
set name: type = expr;   // initialized
```

#### Print Statement (`print`)

```ini
print(expr);
print(expr1, expr2, ..., exprN);
```

The `print` statement is a compiler intrinsic that emits a call to C's `printf`. For each argument, the compiler:
1. Evaluates the expression.
2. Selects the appropriate format string: `"%d"` for int, `"%f"` for float, `"%s"` for str.
3. Creates a global constant for the format string.
4. Emits a `call i32 @printf(i8* fmt, ...)`.

No newline is appended. Multiple arguments are concatenated without a separator.

#### If Statement

```ini
if condition {
    // then branch
}

if condition {
    // then branch
} else {
    // else branch
}

if condition1 {
    // first condition
} else if condition2 {
    // second condition
} else {
    // final else
}
```

The condition must be of type `bool`. The compiler generates:
1. Evaluate condition → `i32`.
2. Compare condition to zero via `icmp ne`.
3. Conditional branch to `then` or `else` basic blocks.
4. Both branches branch to a `merge` block.

The `else if` chain is represented in the AST as nested `Stmt::If` nodes (the `else` branch of an `if` can be another `if`). There is no limit on chain depth.

#### Memory Allocation (`mem alloc`)

```ini
mem alloc << target >> size_expr unit? ;
```

- `target`: An identifier naming a `mem`-typed variable declared in a `var type(dynamic)` block.
- `size_expr`: An `int` expression specifying the number of units.
- `unit` (optional): A suffix indicating the unit size:
  - `B` — byte (1, default)
  - `K` — kilobyte (1024)
  - `M` — megabyte (1,048,576)
  - `G` — gigabyte (1,073,741,824)

The compiler emits `call i8* @malloc(i64 size * multiplier)` and stores the result pointer into the variable's slot.

If the variable already holds an allocation, the old pointer is overwritten (memory leak — programmer is responsible for freeing before re-allocating).

#### Memory Free (`mem free`)

```ini
mem free << target >> ;
mem free << target1, target2 >> ;
mem free << all >> ;
```

- Free a single variable: loads the pointer, calls `free(ptr)`, stores null.
- Free multiple variables: processes targets left to right.
- Free all (`<<all>>`): iterates all scopes, finds all `mem`-typed dynamic variables, frees each, nulls each.

After freeing, the variable's pointer is set to null to prevent double-free. The `mem free << all >>` operation frees every dynamic allocation in the entire function scope.

### 3.7 Memory Management

Insanity provides explicit heap memory management through the `mem` keyword. There is no garbage collector, no ARC, no borrow checker. The programmer has full responsibility for:

1. **Allocation**: Using `mem alloc` to request heap memory from the OS (via `malloc`).
2. **Tracking**: Keeping track of which pointers have been allocated.
3. **Freeing**: Using `mem free` to release memory back to the OS (via `free`).
4. **Use-after-free prevention**: Freeing a pointer sets the slot to null, but copying the pointer before free creates a dangling copy.
5. **Double-free prevention**: The compiler warns (but does not error) when freeing a variable that was never allocated.
6. **Memory leak prevention**: The compiler does not track leaks — allocated memory that is not freed persists for the program's lifetime.

#### Memory Lifecycle

```
Declaration:
  var type(dynamic) { set buf: mem; }
  → alloca i8* (writes null)

Allocation:
  mem alloc <<buf>> 64 B;
  → %ptr = call i8* @malloc(i64 64)
  → store i8* %ptr, i8** %buf

Use:
  // The pointer in buf[i] can be read/written
  // (no language-level dereference operator yet)

Free:
  mem free <<buf>>;
  → %ptr = load i8*, i8** %buf
  → call void @free(i8* %ptr)
  → store i8* null, i8** %buf
```

#### Memory Safety Rules (Checked at Compile Time)

| Rule | Enforcement | Consequence |
|------|-------------|-------------|
| Target must exist | `check_mem_alloc` | Error: undefined variable |
| Target must be `mem` type | `check_mem_alloc` | Error: can only allocate to `mem` |
| Target must be dynamic | `check_mem_alloc` | Error: cannot allocate to static |
| Size must be integer | `check_mem_alloc` | Error: size must be int |
| Free of undefined variable | `check_mem_free` | Error: undefined variable |
| Free of never-allocated | `check_mem_free` | Warning: freeing never-allocated |
| Free of static variable | `check_mem_free` | Error: cannot free static |

### 3.8 The Bang Operator

The bang operator (`!`) is a prefix operator that sets a **priority** on `mem free` statements.

```ini
!mem free << target >>;      // priority 1
!!mem free << target >>;     // priority 2
!!!mem free << target >>;    // priority 3
```

Each `!` increments an internal `u8` priority counter (range 0–255; 0 == no bang).

**Current status**: The priority is parsed and stored in the AST but is **not** acted upon by the semantic analyzer or code generator. All allocations are freed regardless of priority.

> **UPDATE:** The bang-priority prefix on `mem free` is now a **deliberately unbound research surface** — the next research direction for dynamic manual memory management in a language. Its front-end contract is intentionally complete and frozen: `bangs` is lexed as a `!` run (parser.lalrpop:326), folded into `Stmt::MemFree { priority: u8 }` (0–255, 0 == no bang), then *stored and ignored*. Neither `sema.rs` nor `codegen.rs` reads the field (`priority: _` / `..`); every `mem free` unconditionally emits a `free()`. Keeping the operator in the grammar without binding semantics is deliberate: it lets experiments (urgency/deferral of deallocation, destruction-order guarantees, eager-vs-deferred `free`, lifetime/ownership models) be prototyped in prior art as a language question rather than a compiler optimization. Nothing above the AST should assume a meaning for it.

What it could plausibly control, pending that research:

- Reorder `mem free` operations (higher priority freed first).
- Optimize register pressure around high-priority free sites.
- Schedule allocation-free interleaving.

### 3.9 Program Structure and Scoping

#### Valid Program Structure

```ini
ini main() {
    // --- Static variables ---
    var type(static) {
        set a: int = 10;
        set b: str = "hello";
    }

    // --- Dynamic variables ---
    var type(dynamic) {
        set buf: mem;
    }

    // --- Statements ---
    mem alloc <<buf>> 256 B;

    if a > 0 {
        print("positive: ", a);
    } else {
        print("not positive");
    }

    mem free <<buf>>;
}
```

#### Scoping Rules

1. **Global scope** (outermost): Contains the `ini main()` function definition. Currently no global variables are supported.
2. **Function scope**: The body of `ini main()`. All variables declared here (whether inside `var type()` blocks or standalone `set` statements) belong to this scope.
3. **Block scope**: Each `{ }` block (for `if`, `else`, or standalone blocks) creates a new nested scope. Variables declared in inner blocks shadow outer variables of the same name.
4. **Var block scope**: `var type(static/dynamic) { ... }` creates a scope for its declarations, but variables are accessible throughout the enclosing function.

#### Shadowing

Inner scopes may declare variables with the same name as outer scopes:

```ini
ini main() {
    set x: int = 1;
    if true {
        set x: int = 2;  // shadows outer x
        print(x);         // prints 2
    }
    print(x);             // prints 1
}
```

---

## 4. Compiler Architecture

### 4.1 Pipeline Overview

```
Source (.insanity)
    │
    ▼
┌──────────────┐
│    Lexer     │  Logos 0.16 — regex-based tokeniser
│  (lexer.rs)  │  Produces: Result<(usize, Token, usize), ()>
└──────┬───────┘
       │ Token stream
       ▼
┌──────────────┐
│   Parser     │  LALRPOP 0.23 — LALR(1) lane-table parser
│ (parser.lalrpop)│  Produces: ast::Program (AST)
└──────┬───────┘
       │ AST
       ▼
┌──────────────┐
│  Semantic    │  Symbol table, type checking, memory rule validation
│  Analysis    │  Produces: validated AST + Vec<Diagnostic>
│  (sema.rs)   │
└──────┬───────┘
       │ checked AST
       ▼
┌──────────────┐
│  Codegen     │  inkwell 0.9 (LLVM 22 bindings)
│ (codegen.rs) │  Produces: LLVM IR → .o object file
└──────┬───────┘
       │ .o file
       ▼
┌──────────────┐
│   Linker     │  cc -no-pie
│  (main.rs)   │  Links .o + std/io.o + std/mem.o + libc
└──────┬───────┘
       ▼
   Native executable
```

> **UPDATE:** The pipeline is unchanged in shape, but there are now two output modes: the libc path above, and the **freestanding** path (`--freestanding`/`--linker`/`--obj`) which emits a bare `.o` linked with `ld`/a custom linker script — this is how the kernel under `kernel/` is built and booted (QEMU PVH; see `docs/KERNEL.md`). `main.rs` also resolves `use` library imports from `lib/` (see §5.2 for `INSANITY_LIB`).

The compiler runs as a sequence of phases with no intermediate representation beyond the AST. There is no IR transformation and no multi-stage compilation.

> **UPDATE:** Stale — the backend now emits LLVM IR and runs LLVM's new pass manager when `--opt` is above 0. The `default: 0` optimization level still matches this description (no module-level optimization passes); the `-O1/-O2/-O3` pipelines (mem2reg/SROA, inlining, GVN, loop unrolling/vectorization) run at `--opt 1/2/3` (see `CodeGen::emit_object` in `compiler/src/codegen.rs`).

### 4.2 Phase 1: Lexing

**Source file:** `compiler/src/lexer.rs` (186 lines)

> **UPDATE:** Now 281 lines, and the `Token` enum below is missing 11 keywords (`fun return asm while loop volatile break struct use as with`) plus `#` and `.` tokens.

The lexer uses the [Logos](https://docs.rs/logos/0.16) library, a zero-allocation, regex-based tokeniser that produces a `Token` enum.

#### Token Enum

```rust
pub enum Token {
    // Keywords (14)
    Ini, Set, Var, Type, Static, Dynamic,
    Mem, Alloc, Free,
    If, Else, Print,

    // Literals (4)
    Integer(i64), Float(f64), String(String), Bool(bool),

    // Identifiers
    Ident(String),

    // Operators/Punctuation (22)
    LShift, RShift, Bang, Assign, Colon, Semicol, Comma,
    LParen, RParen, LBrace, RBrace, LBracket, RBracket,
    EqEq, NotEq, Lt, Gt, Le, Ge,
    Plus, Minus, Star, Slash, And, Or,

    // Skipped (2)
    Whitespace,  // skipped via logos::skip
    Comment,     // skipped via logos::skip
}
```

#### Lexer Implementation

The `TokenStream` struct wraps `logos::Lexer<'input, Token>` and implements `Iterator<Item = Spanned<Token, usize, ()>>` where each item is `Result<(start_offset, Token, end_offset), ()>`.

Key details:
- Multi-character operators (`<<`, `>>`, `==`, `!=`, `<=`, `>=`, `&&`, `||`) are matched before single-character operators to prevent ambiguity (Logos uses longest-match priority).
- String literals strip the surrounding `"` characters.
- Comments (`//...`) are greedily matched and skipped.
- Whitespace (spaces, tabs, `\n`, `\r`) is skipped.
- Floating point literals require a digit before and after the `.` — `.5` and `5.` are invalid.
- Integer overflow on parse is silently wrapped (Rust's `i64::from_str_radix` behavior).

### 4.3 Phase 2: Parsing

**Source file:** `compiler/src/parser.lalrpop` (264 lines)  
**Generator:** LALRPOP 0.23

> **UPDATE:** Now 577 lines. The grammar structure below is outdated — `Stmt` has ~20 alternatives (adds `fun`, `return`, `struct`, `use`, `asm`, `while`, `loop`, `break`, attribute/annotated forms, etc.), expression grammar adds function calls, `sizeof`, indexing, unary/deref, field access, precedence levels for `!`/`#`, and `Expr`/`Type` support far more variants than shown.

The grammar is a context-free LALR(1) grammar. LALRPOP generates a deterministic parser from the `.lalrpop` file at build time (via `build.rs`).

#### Grammar Structure

```
Program (start symbol)
  └── Stmt* (zero or more statements)

Stmt (14 alternatives)
  ├── Function: "ini" Ident "(" ")" Block
  ├── VarBlock: "var" "type" "(" VarKind ")" Block
  ├── VarDecl (2 forms): "set" Ident ":" Type ("=" Expr)? ";"
  ├── Print: "print" "(" CommaExprs ")" ";"
  ├── If (2 forms): "if" Expr Block ("else" Stmt)?
  ├── Block (nested): "{" Stmt* "}"
  ├── MemAlloc: "mem" "alloc" "<<" Ident ">>" Expr MemSize? ";"
  └── MemFree (2 forms): Bangs? "mem" "free" "<<" IdList ">>" ";"

Expr (7 levels, tiered nonterminals)
  └── OrExpr → AndExpr → EqExpr → CmpExpr → AddExpr → MulExpr → UnaryExpr → PrimaryExpr
```

#### Expression Precedence Encoding

The grammar encodes precedence through nonterminal tiering rather than LALRPOP's `#[precedence]` attribute. Each level is a separate nonterminal:

```
PrimaryExpr  (literals, identifiers, parenthesized)
  └── UnaryExpr  (prefix '-')
       └── MulExpr  (*, /)
            └── AddExpr  (+, -)
                 └── CmpExpr  (<, >, <=, >=)
                      └── EqExpr  (==, !=)
                           └── AndExpr  (&&)
                                └── OrExpr  (||)
                                     └── Expr
```

This approach avoids LALR(1) conflicts that would arise from operator-precedence declarations and provides unambiguous parse trees.

#### AST (Abstract Syntax Tree)

**Source file:** `compiler/src/ast.rs` (147 lines)

> **UPDATE:** Now 304 lines. The AST dump below is incomplete: `Stmt` adds `Fun`, `Return`, `StructDef`, `Use`, `Asm`, `While`, `Loop`, `Break`, attributes, and more; `Expr` adds calls, `sizeof`, indexing, deref, unary ops, and field access; `Type` adds integer/pointer/array kinds; `StructDef` has optional `packed`/`aligned`/`section`/`interrupt`/`naked` attributes.

```rust
pub struct Program {
    pub stmts: Vec<Stmt>,
    pub has_main: bool,
}

pub enum Stmt {
    Function { span: Span, name: String, body: Vec<Stmt> },
    VarBlock { span: Span, kind: VarKind, vars: Vec<VarDecl> },
    VarDecl { span: Span, name: String, ty: Type, init: Option<Expr> },
    Print { span: Span, args: Vec<Expr> },
    If { span: Span, condition: Expr, then_block: Vec<Stmt>, else_stmt: Option<Box<Stmt>> },
    Block(Vec<Stmt>),
    MemAlloc { span: Span, target: String, size: Expr, unit: Option<MemUnit> },
    MemFree { span: Span, priority: u8, targets: Vec<String> },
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
pub enum BinOp { Add, Sub, Mul, Div, Eq, Neq, Lt, Gt, Le, Ge, And, Or }
pub type Span = (usize, usize);
```

#### MemUnit Multipliers

| Unit | Multiplier |
|------|-----------|
| `B` | 1 |
| `K` | 1024 |
| `M` | 1,048,576 |
| `G` | 1,073,741,824 |

### 4.4 Phase 3: Semantic Analysis

**Source files:** `compiler/src/sema.rs` (320 lines), `compiler/src/symbol.rs` (58 lines), `compiler/src/error.rs` (58 lines)

> **UPDATE:** Line counts are now `sema.rs` 654, `symbol.rs` 69, `error.rs` 58. The analyzer additionally handles `fun` declarations/params, `return` type checking, structs, pointers, arrays, `use` imports (via `main.rs`), and freestanding validation.

The semantic analyzer performs three passes on the AST (merged into a single traversal):

#### Pass A: Scope Resolution

Uses `SymbolTable` (a stack of `HashMap<String, Symbol>`) to:
- Declare variables when entering `set` statements.
- Look up variables when encountering identifier expressions.
- Enter/exit scopes for blocks and functions.
- Detect: duplicate declarations, undefined variable references.

#### Pass B: Type Checking

For each expression and statement:
- **Variable declarations**: The initializer type must match the declared type.
- **If conditions**: Must be `bool`.
- **Print**: Arguments must be printable (not `void`).
- **Binary operations**: Operands are type-checked for compatibility.
- **Mem alloc size**: Must be `int`.
- **Mem alloc target**: Must be `mem`-typed and declared in `dynamic` block.

#### Pass C: Memory Rule Enforcement

- **Allocation targets**: Checked for `dynamic` kind and `mem` type.
- **Free targets**: Checked for existence, `dynamic` kind, and prior allocation status.
- **Static free**: Error — cannot free a static variable.
- **Unallocated free**: Warning — freeing memory that was never allocated.

#### Symbol Table

```rust
pub struct Symbol {
    pub ty: Type,
    pub kind: VarKind,
    pub mem_allocated: bool,
}

pub struct SymbolTable {
    scopes: Vec<HashMap<String, Symbol>>,
}
```

Methods:
- `declare(name, symbol)` — adds to current scope; errors on duplicate.
- `lookup(name)` — searches from innermost to outermost scope.
- `lookup_mut(name)` — mutable lookup for updating `mem_allocated` flag.
- `enter_scope()` / `exit_scope()` — push/pop scope stack.

#### Diagnostic System

```rust
pub enum Severity { Error, Warning }

pub struct Diagnostic {
    pub severity: Severity,
    pub span: Span,
    pub message: String,
}
```

The `pretty_print` method formats diagnostics with source context:

```
  error: type mismatch: expected 'int', got 'str'
   --> line 3:12
    |
  3 |     set x: int = "hello";
    |                ^^^^^^^^^
```

### 4.5 Phase 4: Code Generation

**Source file:** `compiler/src/codegen.rs` (558 lines)

> **UPDATE:** Now 1654 lines. It additionally codegens `fun` calls + args/returns, struct allocation/field access, pointer arithmetic/deref, arrays, `while`/`loop`, `asm`, `sizeof`, attributes, string constants/unescaping, and the freestanding path for `kernel/`.

The code generator uses [inkwell](https://docs.rs/inkwell/0.9) (safe Rust bindings for LLVM 22) to emit LLVM IR. It maintains:

- `context`: LLVM `Context` (owns all LLVM state).
- `module`: LLVM `Module` (contains functions, globals, and metadata).
- `builder`: LLVM `Builder` (instruction insertion point).
- `variables`: Stack of `HashMap<String, VariableInfo>` (maps variable names to LLVM `PointerValue` + type info).
- `current_function`: Current LLVM `FunctionValue` being built.
- Extern function declarations: `printf`, `malloc`, `free`.

#### Variable Layout

| Type | LLVM alloca type | Memory |
|------|------------------|--------|
| `int` | `i32` | 4-byte stack slot |
| `float` | `f64` | 8-byte stack slot |
| `bool` | `i32` | 4-byte stack slot (stores 0 or 1) |
| `str` | `i8*` | 8-byte pointer slot |
| `mem` | `i8*` | 8-byte pointer slot, initialized to null |

#### Code Generation Patterns

**Function entry:**
```llvm
define i32 @main() {
entry:
    %x = alloca i32, align 4
    %buf = alloca i8*, align 8
    store i8* null, i8** %buf
    ; ... body ...
    ret i32 0
}
```

**Variable access (load):**
```llvm
%val = load i32, i32* %x, align 4
```

**Print (int):**
```llvm
@fmt_int = private unnamed_addr constant [3 x i8] c"%d\00"
; ...
%call = call i32 (i8*, ...) @printf(i8* @fmt_int, i32 %val)
```

**Print (string):**
```llvm
@str = private unnamed_addr constant [6 x i8] c"hello\00"
@fmt_str = private unnamed_addr constant [3 x i8] c"%s\00"
; ...
%call = call i32 (i8*, ...) @printf(i8* @fmt_str, i8* @str)
```

**If-else:**
```llvm
%cond = icmp ne i32 %val, 0
br i1 %cond, label %if_then, label %if_else

if_then:
    ; ... then block ...
    br label %if_merge

if_else:
    br label %if_merge

if_merge:
    ; ...
```

**Mem alloc:**
```llvm
%size = mul i64 %ext_size, 1024   ; for K units
%ptr = call i8* @malloc(i64 %size)
store i8* %ptr, i8** %buf
```

**Mem free:**
```llvm
%ptr = load i8*, i8** %buf
call void @free(i8* %ptr)
store i8* null, i8** %buf
```

**Binary operations:**

| Insanity op | LLVM instruction |
|-------------|-----------------|
| `+` | `add` |
| `-` | `sub` |
| `*` | `mul` |
| `/` | `sdiv` (signed) |
| `==` | `icmp eq` → `zext i1 to i32` |
| `!=` | `icmp ne` → `zext` |
| `<` | `icmp slt` → `zext` |
| `>` | `icmp sgt` → `zext` |
| `<=` | `icmp sle` → `zext` |
| `>=` | `icmp sge` → `zext` |
| `&&` | `icmp ne` both → `and` → `zext` |
| `\|\|` | `icmp ne` both → `or` → `zext` |

#### Module Verification

After code generation, the module is verified with `module.verify()`. If verification fails (e.g., malformed IR, inconsistent types), the error is reported and compilation aborts.

#### Object File Emission

```rust
let target_machine = target.create_target_machine(
    &triple, "generic", "",
    self.opt_level,                       // OptimizationLevel from --opt
    RelocMode::Default,
    CodeModel::Default,
)?;
target_machine.write_to_file(&module, FileType::Object, path)?;
```

The target machine is configured for the native host. No cross-compilation support is implemented.

#### Optimization Pipeline (`--opt`)

At optimization levels above 0, the IR is first run through LLVM's new pass manager before object code is emitted (`CodeGen::emit_object` in `compiler/src/codegen.rs`):

```rust
if self.opt_level != OptimizationLevel::None {
    let level = match self.opt_level { /* None→0, Less→1, Default→2, Aggressive→3 */ };
    let pipeline = format!("default<O{}>", level);
    let options = PassBuilderOptions::create();
    self.module.run_passes(&pipeline, &target_machine, options)?;
}
```

- The flags `--opt 0|1|2|3` map to `OptimizationLevel::None|Less|Default|Aggressive`, which are passed **both** to the pass manager (via the `default<O1|O2|O3>` pipeline string) and to the target machine's `create_target_machine` (driving backend codegen — instruction scheduling, register allocation effort, etc.).
- The `default<O#>` pipeline is LLVM's canonical clang-equivalent pass set: `mem2reg`/`SROA` (promotes stack allocas to SSA registers), function inlining, GVN, licm + loop unrolling/vectorization, and dead-code elimination.
- The default (`--opt 0`) is intentionally unoptimized and identical to the compiler's historical behavior — pure lowering, every variable a stack slot. This keeps `-O0` builds predictable and is the safe default while open codegen bugs (see §3.5) exist.
- At `>0`, the module is still verified before optimization (`compile()`), and `run_passes` reports an error if the pipeline fails.

Verified ad-hoc (five classic integer benchmarks — fib, nqueens, sieve, matmul, quicksort — built identically in Insanity/C/C++ and timed best-of-5 on x86-64): all produced byte-for-byte identical stdout at `-O0` and `-O2`, runtime dropped ~2–9× at `-O2` (to roughly parity with gcc `-O2`), and `kernel/kernel.insanity` (freestanding, `--freestanding --linker kernel/kernel.ld`) built and booted unchanged at `--opt 2`.

### 4.6 Phase 5: Linking

**Source file:** `compiler/src/main.rs` (`cmd_insane` / `cmd_build` functions)

After LLVM produces a `.o` object file, the compiler invokes the system C compiler (`cc`) as a linker:

```bash
cc -no-pie -o <output> <output>.o -L <std_dir> -l:io.o -l:mem.o -lc
```

Flags:
- `-no-pie`: Required because LLVM-generated code uses absolute relocations in the `.rodata` section for global string constants. Without this flag, the linker would produce position-independent code that cannot resolve these absolute addresses.
- `-L <std_dir>`: Points to the directory containing `io.o` and `mem.o`.
- `-l:io.o -l:mem.o`: Link the pre-compiled standard library objects (the `:` prefix forces exact filename matching in GNU ld).
- `-lc`: Link the C standard library (provides `printf`, `malloc`, `free`).

After successful linking, the intermediate `.o` file is removed.

---

## 5. The Compiler CLI

### 5.1 Usage

The compiler binary is named `insane` for everyday use, or `insanity-compiler` by its package name. It supports two CLI styles:

#### Modern CLI (recommended)

```bash
insane --f source.insanity              # compile → a.out
insane --f source.insanity --b output   # compile → output binary
insane --f source.insanity --opt 2      # compile with LLVM -O2 pipeline
insane --help                           # print help
```

> **UPDATE:** The modern CLI also has freestanding/linker flags used for the kernel: `insane --f <file> --freestanding --linker kernel.ld -o kernel.elf` and `insane --f <file> --obj out.o` (emit bare object). See `compiler/src/main.rs`.

> **UPDATE:** `--opt <0-3>` (default `0`) selects the LLVM optimization level. At `>0` the compiler runs LLVM's new pass manager pipeline (`default<O1|O2|O3>`) over the IR plus the backend's codegen at the matching level, so stack-allocated variables are promoted to registers, functions are inlined, and loops are unrolled/vectorized. At `0` (the default) no module-level passes run and machine code is emitted verbatim, which matches the compiler's historic behavior. Verified: the five integer benchmarks (fib, nqueens, sieve, matmul, quicksort) produce identical output at `-O0` and `-O2`, ~2–9× faster at `-O2`, and `kernel/kernel.insanity` (freestanding) builds and boots unchanged at `--opt 2`.

#### Legacy CLI

```bash
insanity build source.insanity -o output       # compile to binary
insanity check source.insanity                 # type-check only (no codegen)
insanity emit-ir source.insanity               # print LLVM IR to stdout
insanity help                                  # print help
```

#### Exit Codes

| Code | Meaning |
|------|---------|
| 0 | Success — binary produced, or check passed |
| 1 | Compilation error — lex, parse, sema, codegen, or linker failure |

### 5.2 Environment Variables

| Variable | Description | Default |
|----------|-------------|---------|
| `INSANITY_STD` | Path to the `std/` directory containing `io.o` and `mem.o` | Auto-detected (see below) |
| `INSANITY_LIB` | Path to the `lib/` directory containing `.insanity` library modules for `use` imports | Auto-detected (see below) |

> **UPDATE:** `INSANITY_LIB` is the new knob for `use`-import resolution (added when the old hard-coded `/home/aarav/Insanity/lib/` fallback was removed from `compiler/src/main.rs`).

### 5.3 std/ Path Resolution

The compiler searches for the `std/` directory in the following order:

1. **`$INSANITY_STD`** — If set and the directory exists, use it. Warns if set but not found.
2. **Binary-relative `std/`** — Next to the `insane` binary itself.
3. **Binary-relative `../std/`** — When the binary is in a subdirectory (e.g., `compiler/target/release/` → `compiler/std/`).
4. **User-local install** — `$HOME/.local/share/insanity/std/`
5. **Current working directory** — A `std/` subdirectory in CWD.
6. **Failure** — If none found, the compiler prints an error and exits.

> **UPDATE:** Library `lib/` resolution for `use` works the same way with `INSANITY_LIB`: env var → CWD `lib/` and `../lib/` → binary-relative `lib/`, `../lib/`, `../../lib/` → `$HOME/.local/share/insanity/lib/` → error if not found (see `load_library` in `compiler/src/main.rs`).

---

## 6. Standard Library

The standard library consists of two C source files, compiled to `.o` objects that are linked into every Insanity binary. The library wrapping functions are not directly callable from Insanity (since user-defined function calls are not yet implemented), but they serve as the bedrock for the compiler's own intrinsic operations.

> **UPDATE:** Stale. User-defined `fun` calls are implemented, so `std/io.*` and `std/mem.*` *are* callable now; the compiler still emits direct `printf`/`malloc`/`free` for `print`/`mem alloc`/`mem free`. Also, the freestanding world has its own pure-Insanity standard library under `lib/` (`std/`, `arch/`, `dev/`, `ds/`, `fs/`, `kern/`, `net/` — see `docs/LIBS.md`); this section describes only the C runtime objects `std/io.o`/`std/mem.o` used by libc builds.

### 6.1 I/O Library (`std/io`)

**Source:** `std/io.c` and `std/io.h`

```c
void io_print_string(const char *s);   // printf("%s", s)
void io_print_int(long long i);        // printf("%lld", i)
void io_print_float(double f);         // printf("%f", f)
void io_print_bool(int b);             // printf("%s", b ? "true" : "false")
void io_print_ln(void);                // printf("\n")
char* io_read_line(void);              // fgets/getline from stdin
```

The compiler currently emits direct calls to `printf` rather than wrapping through `io_*` functions. The library is maintained for future expansion when user-defined functions are implemented.

### 6.2 Memory Library (`std/mem`)

**Source:** `std/mem.c` and `std/mem.h`

```c
void*  mem_alloc(size_t size);         // malloc(size)
void*  mem_realloc(void *p, size_t s); // realloc(p, s)
void   mem_free(void *p);              // free(p)
void   mem_copy(void *d, const void *s, size_t n); // memcpy(d, s, n)
void   mem_zero(void *p, size_t n);    // memset(p, 0, n)
```

The compiler currently emits direct calls to `malloc` and `free` rather than wrapping through `mem_*`. The library is maintained for future expansion.

---

## 7. Examples

> **UPDATE:** These examples are all legacy `ini main()` programs and still compile/run as shown, but they no longer demonstrate the current language — see `lib/` and `kernel/` for modern `fun`-based code (and `examples/` + `tests/` in the repo for more). The example files themselves were verified in this repo state: `hello`, `sum` (5050), `mem` (5050) all run.

### 7.1 Hello World

```ini
ini main() {
    print("hello world");
}
```

**Compilation and output:**
```bash
$ insane --f hello.insanity --b hello
built: hello
$ ./hello
hello world
```

**Generated LLVM IR (simplified):**
```llvm
@str = private unnamed_addr constant [12 x i8] c"hello world\00"
@fmt_str = private unnamed_addr constant [3 x i8] c"%s\00"

define i32 @main() {
entry:
    %call = call i32 (i8*, ...) @printf(i8* @fmt_str, i8* @str)
    ret i32 0
}
```

### 7.2 Integer Arithmetic

```ini
ini main() {
    set n: int = 100;
    set sum: int = n * (n + 1) / 2;
    print(sum);
}
```

**Output:**
```bash
$ insane --f sum.insanity --b sum && ./sum
5050
```

**Explanation:** Computes the sum 1 + 2 + ... + 100 using Gauss's formula: `n * (n + 1) / 2`. Demonstrates operator precedence — `(n + 1)` is evaluated first due to parentheses, then multiplication, then division (left-to-right at the same level).

### 7.3 Memory Allocation and Freeing

```ini
ini main() {
    var type(dynamic) {
        set buf: mem;
    }

    mem alloc <<buf>> 64 B;
    mem free <<buf>>;

    mem alloc <<buf>> 128 K;
    mem free <<all>>;

    set n: int = 100;
    set sum: int = n * (n + 1) / 2;
    print(sum);
}
```

**Output:**
```bash
$ insane --f mem.insanity --b mem && ./mem
5050
```

**Explanation:**
1. Declares `buf` as a dynamic `mem` pointer.
2. Allocates 64 bytes → `malloc(64)`.
3. Frees `buf` individually → `free(ptr)`, slot zeroed.
4. Allocates 131,072 bytes (128 KB) → `malloc(131072)`.
5. Frees all dynamic allocations → `free` called on `buf`, slot zeroed.
6. Then computes and prints 5050 using static integer arithmetic.

### 7.4 Control Flow

```ini
ini main() {
    set x: int = 42;

    if x == 42 {
        print(1);
    } else {
        print(0);
    }

    if x > 10 {
        print(2);
    }

    if x > 100 {
        print(3);
    } else if x > 20 {
        print(4);
    } else {
        print(5);
    }
}
```

**Output:**
```bash
$ insane --f ifelse.insanity --b ifelse && ./ifelse
124
```

**Explanation:**
1. `x == 42` → true → prints `1`.
2. `x > 10` → true → prints `2`.
3. `x > 100` → false → checks `else if x > 20` → true → prints `4`.
4. Final output: `124` (no newlines between prints).

**LLVM control flow diagram for the first if-else:**
```
entry
  |
  v
icmp eq i32 42, %x → i1 %cond
  |
  +--[true]--> if_then: print(1) --> if_merge
  |
  +--[false]-> if_else: print(0) --> if_merge
                                       |
                                       v
                                  rest of program
```

### 7.5 Composite Program

```ini
ini main() {
    var type(static) {
        set limit: int = 10;
        set name: str = "Insanity";
    }

    var type(dynamic) {
        set buffer: mem;
        set backup: mem;
    }

    mem alloc <<buffer>> limit K;
    mem alloc <<backup>> 1 M;

    print("allocated ", limit, " KB for ", name);

    if limit > 0 {
        print(": limit is positive");
    } else {
        print(": limit is zero or negative");
    }

    mem free <<all>>;
}
```

**Expected output:**
```
allocated 10 KB for Insanity: limit is positive
```

---

## 8. Compiler Internals

### 8.1 AST Reference

The AST is defined in `compiler/src/ast.rs`. Key structural properties:

> **UPDATE:** The table below is the MVP AST; `ast.rs` is now 304 lines and the real node set is much bigger — `Stmt::Fun`, `Stmt::Return`, `Stmt::StructDef`, `Stmt::Use`, `Stmt::Asm`, `Stmt::While`/`Stmt::Loop`/`Stmt::Break`, attribute-wrapped forms, plus call/index/deref/sizeof/unary expressions and pointer/array integer types. `Program` no longer carries `has_main`. Treat this table as historical.

| Node | Fields | Parent |
|------|--------|--------|
| `Program` | `stmts: Vec<Stmt>`, `has_main: bool` | Root |
| `Stmt::Function` | `span`, `name: String`, `body: Vec<Stmt>` | `Program.stmts` |
| `Stmt::VarBlock` | `span`, `kind: VarKind`, `vars: Vec<VarDecl>` | `Program.stmts` / `Function.body` |
| `Stmt::VarDecl` | `span`, `name`, `ty: Type`, `init: Option<Expr>` | `Program.stmts` / `VarBlock.vars` |
| `Stmt::Print` | `span`, `args: Vec<Expr>` | Any statement list |
| `Stmt::If` | `span`, `condition: Expr`, `then_block`, `else_stmt` | Any statement list |
| `Stmt::Block` | `Vec<Stmt>` | Any statement list (naked `{}`) |
| `Stmt::MemAlloc` | `span`, `target: String`, `size: Expr`, `unit: Option<MemUnit>` | Any statement list |
| `Stmt::MemFree` | `span`, `priority: u8`, `targets: Vec<String>` | Any statement list |

**In-memory invariants:**
- A `Stmt::VarDecl` inside a `Stmt::VarBlock` has its `init` optional, but the `ty` and `name` are always present.
- `Stmt::If` with an `else if` chain: the `else_stmt` field contains a `Box<Stmt::If>` recursively.
- `Expr::BinaryOp` with unary negation: represented as `0 - expr`.

### 8.2 LLVM IR Generation Patterns

#### Global String Constants

```rust
let global = builder.build_global_string_ptr(s, "str").unwrap();
```

LLVM IR:
```llvm
@str = private unnamed_addr constant [6 x i8] c"hello\00"
```

The `.rodata` section contains these constants. Because the addresses are absolute, the linker requires `-no-pie`.

#### Conditional Branching for `if`

The compiler always generates three basic blocks: `then`, `else`, and `merge`. Even when there is no `else` clause, the empty `else` block simply branches unconditionally to `merge`. This ensures SSA-form PHI nodes can be placed in `merge` if needed in the future.

#### Function Return

All `main` functions return `i32 0` regardless of program behavior. There is no way for an Insanity program to specify an exit code.

> **UPDATE:** Stale. `fun main(): int { ... return N; }` now propagates `N` to the process exit status (verified: `return 42` → `$? == 42`). Bare `ini main()` still always returns 0.

### 8.3 Diagnostic System

The diagnostic system (`compiler/src/error.rs`) provides:

- `Severity::Error` — Compilation must stop. Return code 1.
- `Severity::Warning` — Compilation may continue. Output to stderr.

The `pretty_print` method generates formatted output:

```
  error: undefined variable 'undefined_var'
   --> line 5:8
    |
  5 |     print(undefined_var);
    |           ^^^^^^^^^^^^^
```

Format fields:
- Indentation: 2 spaces before severity.
- Severity and message on the first line.
- `--> line:col` pointer on the second line.
- Source line with line number.
- Caret underline showing the span.

### 8.4 Symbol Table

The symbol table (`compiler/src/symbol.rs`) uses a standard scoped approach:

```rust
struct SymbolTable {
    scopes: Vec<HashMap<String, Symbol>>,
}
```

- **`declare`** inserts into the innermost scope. Fails if the name already exists in that scope.
- **`lookup`** searches from innermost to outermost. Returns the first match.
- **`lookup_mut`** same as lookup but returns `&mut Symbol` for mutation.
- **`enter_scope`** pushes an empty HashMap.
- **`exit_scope`** pops the innermost HashMap (all variables declared in that scope are dropped).

Scope boundaries:
- Function body (`ini main() { ... }`) → enters a new scope.
- `var type(...)` blocks → enter a new scope.
- `if` / `else` blocks → enter new scopes.
- Standalone `{ }` blocks → enter new scopes.

> **UPDATE:** Stale in spirit — symbol tables now also track global constants, function names, `fun` parameters, and `struct` definitions; see `compiler/src/symbol.rs` (69 lines) and `compiler/src/sema.rs`.

---

## 9. Building from Source

### 9.1 Prerequisites

| Dependency | Version | Purpose |
|-----------|---------|---------|
| Rust toolchain | Nightly (edition 2024) | Compiler source compilation |
| LLVM | 22.x | LLVM backend via inkwell |
| `lld` | System default | LLVM linker dependency |
| `cc` (gcc or clang) | System default | Linking the final binary |
| `make` | System default | Building std/*.o |
| LALRPOP | 0.23 | Grammar compilation (build dep) |

### 9.2 Build Instructions

```bash
# 1. Clone the repository
cd Insanity

# 2. Build the compiler binary
cd compiler
cargo build --release

# 3. Copy the binary to the project root
cp target/release/insanity-compiler ../insane

# 4. Build the standard library (if needed)
cd ../std
cc -c io.c -o io.o
cc -c mem.c -o mem.o
```

### 9.3 Verification

```bash
# Test hello world
cd ..
./insane --f examples/hello.insanity --b hello_test
./hello_test
# Expected output: hello world

# Test sum
./insane --f examples/sum.insanity --b sum_test
./sum_test
# Expected output: 5050

# Test memory
./insane --f examples/mem.insanity --b mem_test
./mem_test
# Expected output: 5050

# Test type checking (should fail)
./insane --f nonexistent.insanity
# Expected: error message

# Test LLVM IR emission
./insane --f examples/hello.insanity --b /dev/null --print-ir
# Or use legacy command:
# insanity emit-ir examples/hello.insanity
```

---

## 10. Project Structure

```
Insanity/
│
├── insane                      # Pre-built release binary (compiler executable)
├── ROADMAP.md                  # Build roadmap with phases, milestones, timeline
├── .gitignore                  # Git ignore rules
│
├── docs/                       # Design and development documentation
│   ├── idea.txt                # Original language conception notes (raw ideas)
│   ├── plan.md                 # Detailed language design plan with syntax evolution
│   ├── v2_PLAN.md              # Kernel-development roadmap (freestanding toolchain)
│   ├── KERNEL.md               # Kernel dev status: what's done, planned, and left
│   └── LIBS.md                 # Mini-wikipedia reference for every library in lib/
│
├── kernel/                     # The Insanity kernel (x86-64)
│   ├── boot32.S                # 32-bit → 64-bit assembly bootstrap (ELF entry)
│   ├── kernel.insanity         # Multiboot2 header, _start, kernel_main
│   ├── kernel.ld               # Custom linker script (PHDRS, .note.Xen, layout)
│   └── kernel.elf              # Built kernel image (gitignored)
│
├── lib/                        # Freestanding Insanity libraries (kernel stdlib)
│   │                           # std/, arch/, dev/, ds/, fs/, kern/, net/ — see docs/LIBS.md
│
├── tests/                      # Compiler regression tests (freestanding builds)
│
├── examples/                   # Example .insanity programs
│   ├── hello.insanity          # Hello world (minimal program)
│   ├── sum.insanity            # Gauss sum 1..100 via formula
│   └── mem.insanity            # Memory management demo (alloc, free, all)
│
├── std/                        # Runtime C standard library
│   ├── io.c                    # I/O functions (io_print_string, etc.)
│   ├── io.h                    # I/O function declarations
│   ├── io.o                    # Pre-compiled I/O object file
│   ├── mem.c                   # Memory functions (mem_alloc, mem_free, etc.)
│   ├── mem.h                   # Memory function declarations
│   └── mem.o                   # Pre-compiled memory object file
│
└── compiler/                   # Rust compiler source tree
    ├── Cargo.toml              # Rust project manifest (deps: inkwell 0.9, logos 0.16, lalrpop-util 0.23)
    ├── Cargo.lock              # Dependency lockfile
    ├── build.rs                # Build script (LALRPOP grammar generation)
    │
    ├── src/
    │   ├── main.rs             # CLI driver, compilation pipeline, linker integration (327 lines)
    │   ├── lexer.rs            # Logos-based tokeniser — Token enum, TokenStream iterator (186 lines)
    │   ├── parser.lalrpop      # LALRPOP LALR(1) grammar — 14 nonterminals, 36 productions (264 lines)
    │   ├── parser.rs           # Generated parser (gitignored typically, output of LALRPOP)
    │   ├── ast.rs              # AST definitions — Program, Stmt, Expr, Type, VarKind, etc. (147 lines)
    │   ├── sema.rs             # Semantic analysis — scope resolution, type checking, mem rules (320 lines)
    │   ├── codegen.rs          # LLVM IR code generation via inkwell — compile, emit, linking (558 lines)
    │   ├── error.rs            # Diagnostic struct, Severity enum, pretty-print formatting (58 lines)
    │   └── symbol.rs           # Symbol table — scoped HashMap, declare/lookup/enter_scope/exit_scope (58 lines)
    │
    ├── std/                    # Source for the C runtime library
    │   ├── io.c / io.h         # I/O C source
    │   └── mem.c / mem.h       # Memory C source
    │
    └── tests/                  # Test directory (empty, reserved for future use)
```

**File size summary:**

> **UPDATE:** The file sizes below are the MVP numbers; the compiler is now ~4,271 lines. Current `wc -l`: `codegen.rs` 1654, `main.rs` 657, `sema.rs` 654, `parser.lalrpop` 577, `lexer.rs` 281, `ast.rs` 304, `symbol.rs` 69, `error.rs` 58. The repo also gained `lib/` (30 freestanding Insanity modules), `kernel/` (boot32.S, kernel.insanity, kernel.ld), `tests/`, `examples/`, and the `docs/` files below.

| File | Lines | Purpose |
|------|-------|---------|
| `codegen.rs` | 1654 | LLVM IR emission (functions, structs, pointers, arrays, freestanding) |
| `main.rs` | 657 | CLI, pipeline orchestration, linker, `use` import resolution |
| `sema.rs` | 654 | Semantic analysis, type checking, mem rules |
| `parser.lalrpop` | 577 | LALR(1) grammar specification |
| `lexer.rs` | 281 | Tokeniser |
| `ast.rs` | 304 | AST type definitions |
| `error.rs` | 58 | Diagnostic formatting |
| `symbol.rs` | 69 | Symbol table |

**Total compiler source: ~4,271 lines of Rust + 577 lines of LALRPOP grammar.**

---

## 11. Roadmap

The project follows a phased build plan detailed in `ROADMAP.md`, with the kernel track in `docs/v2_PLAN.md` and up-to-date status in `docs/KERNEL.md`. Current status:

### Completed

| Phase | Description | Status |
|-------|-------------|--------|
| Phase 0 | Project scaffold, dependencies, build system | ✓ Complete |
| Phase 1 | Lexer — Logos tokenisation, all keywords and operators | ✓ Complete |
| Phase 2 | Parser — LALRPOP grammar, full AST, expression precedence | ✓ Complete |
| Phase 3 | Semantic analysis — symbol table, type checking, memory rules | ✓ Complete |
| Phase 4a | Codegen core — LLVM module, printf intrinsic, hello world | ✓ Complete |
| Phase 4b | Codegen variables — alloca, store, load for all types | ✓ Complete |
| Phase 4c | Codegen memory — malloc/free FFI, mem alloc/free | ✓ Complete |
| Phase 4d | Codegen control flow — if/else with LLVM basic blocks | ✓ Complete |
| Phase 5 | CLI driver — build, check, emit-ir commands | ✓ Complete |
| Phase 6 | Standard library — io.c, mem.c, linking | ✓ Complete |

### In Progress / Planned

| Phase | Description | Status |
|-------|-------------|--------|
| Phase 4e | LLVM optimisation passes | ⬜ Not started |
| Phase 7 | Test suite (unit + integration) | ⬜ Not started |
| Phase 8 | Extensions: loops, functions, pointers, arrays, structs | ⬜ Future |

> **UPDATE:** Phase 8 is effectively **done** — `fun` functions, `return`, `while`, `loop`, pointers (`*T`, `*volatile T`), arrays, `struct`, `asm`, `use` imports, attributes, and freestanding kernel builds are all implemented (see `docs/v2_PLAN.md`, `docs/KERNEL.md`, `docs/LIBS.md`). What remains: optimisation passes (4e) and a real test harness (7).

### Milestones Achieved

| Milestone | Verification |
|-----------|-------------|
| M0 — Project compiles | `cargo build` succeeds |
| M1 — Lexer works | Tokenises all valid programs |
| M2 — Parser works | All examples parse to valid AST |
| M3 — Semantic analysis works | Type errors correctly reported |
| M4a — Hello world compiles | `ini main() { print("hello"); }` → runs, prints "hello" |
| M4b — Variables work | Static/dynamic vars compile and run correctly |
| M4c — Memory management works | `mem alloc` / `mem free` compile and run without crashes |
| M4d — Control flow works | `if`/`else` branches correctly at runtime |
| M5 — CLI works | `insane --f`, `insanity build/check/emit-ir` all work |
| M6 — Std libs linked | `io.o` and `mem.o` linked into every binary |

---

## 12. Design Decisions and Deviations

### Deviations from Original Concept (`docs/idea.txt`)

| Original Concept | Current Implementation | Rationale |
|-----------------|----------------------|-----------|
| `set x{}` (curly braces for type) | `set x: int;` (colon + type annotation) | Curly braces were ambiguous; explicit type annotation required for static typing |
| `if [condition] (body)` | `if cond { body }` | Square brackets and parentheses were non-standard; curly braces match C++ convention |
| `mem alloc << x >> '100M'` | `mem alloc <<x>> 100 M;` | String-delimited sizes were awkward for parsing; space-separated is cleaner |
| `!mem free << all` (no closing `>>`) | `!mem free <<all>>;` | Consistent << >> syntax; all delimiters must match |
| Multiple `ini` functions | Exactly one `ini main()` | Simplifies codegen and linker; supports future extension to user functions |
| iostream as standard library | Custom `io.c` wrapping printf | iostream is C++-specific; C's printf is universally available and linkable |
| `if else` as separate keyword | `else if` via nested `if` in `else` branch | Follows C/C++ convention; no special grammar needed |
| Return statements | Implicit `return 0` | All main functions return 0; no user returns needed for MVP |
| `set x: int;` without var block | Supported both in and out of var type blocks | Flexibility; standalone declarations are convenient |
| Multi-threading | Not implemented | Beyond MVP scope |

> **UPDATE:** Two rows are obsolete: "Exactly one `ini main()`" (multiple `fun` functions + `fun main`/`fun _start` now supported) and "Implicit `return 0`" (`return expr` is implemented and `fun main(): int` exit codes propagate). Rows below this marker remain accurate for the MVP path.

### Design Choices

1. **Zero runtime**: No CRT startup code beyond what `cc` provides. The `_start` entry point is provided by the C runtime, which calls `main`.

2. **`-no-pie` linking**: Required because LLVM's `GlobalStringPtr` emits absolute addresses in `.rodata`. Position-independent executables would need RIP-relative addressing for these constants.

3. **`bool` as `i32`**: Booleans are stored as 4-byte integers to match C's `printf` ABI requirements. The `%d` format specifier expects a 4-byte argument.

4. **`printf` over `write` syscall**: Using libc's `printf` provides formatted output without implementing integer-to-string conversion. This is a pragmatic choice for the MVP.

5. **Single function only**: User-defined functions would require a calling convention, stack frame management, parameter passing, and return value handling. These are deferred to Phase 8.

> **UPDATE:** Obsolete — user functions, parameters, calls, and return values are implemented (addressed in §13/§11, `compiler/src/codegen.rs`).

6. **No `while`/`for` loops**: Loop constructs require LLVM `br` back-edges and PHI nodes for induction variables. Deferred to Phase 8.

> **UPDATE:** Obsolete — `while` and `loop` (+ `break`) are implemented. `for` is not (still sugar only).

7. **LALRPOP over hand-written parser**: LALRPOP's LALR(1) algorithm provides unambiguous grammar specification with conflict detection at compile time. A hand-written recursive descent parser would be more flexible but more error-prone.

---

## 13. Future Work

### Short-term (Post-MVP)

1. **LLVM optimisation passes**: Add PassBuilder to run -O2 level optimisations before object emission.
2. **Test suite**: Unit tests for each module, integration tests that compile and run programs, error-case tests.
3. **Float operations**: Current codegen only handles integer binary ops; float `fadd`/`fsub`/`fmul`/`fdiv` need implementation.
4. **String comparison**: `==` and `!=` for string types (currently only integer comparison is supported).

### Medium-term

5. **While loops**: `while condition { body }` with LLVM `br` back-edge.
6. **For loops**: `for init; condition; increment { body }` syntactic sugar.
7. **User-defined functions**: Parameters, return values, non-void return types.
8. **Pointer dereference**: `*ptr` expression to read/write through a `mem` pointer.

### Long-term

9. **Arrays**: Static arrays (`int[10]`) and dynamic arrays (`mem` + size).
10. **Structs**: Composite types with field access.
11. **Match/switch**: Pattern-matching control flow.
12. **Self-hosting**: Rewrite the compiler in Insanity itself.
13. **Package manager**: `insanity-pkg` for dependency management.
14. **Language server**: LSP protocol implementation for editor support.
15. **Cross-compilation**: Target triple support for non-host architectures.

> Note: much of the medium/long-term list above (functions, pointers, arrays, structs, while loops, freestanding builds) has **already been implemented** — see the `docs/` files below for the current reality.

---

## 14. Documentation

The `docs/` directory tracks the language, the kernel, and every library:

| File | What it covers |
|------|----------------|
| [`docs/KERNEL.md`](./docs/KERNEL.md) | Kernel development status: boot architecture (`boot32.S`, linker script, multiboot2 + PVH), what has been built, what is planned, and what is still left to do |
| [`docs/LIBS.md`](./docs/LIBS.md) | Mini-wikipedia reference for every library in `lib/` — function-by-function, with notes on stubs and gaps |
| [`docs/v2_PLAN.md`](./docs/v2_PLAN.md) | The roadmap for turning Insanity into a systems/kernel toolchain |
| [`docs/plan.md`](./docs/plan.md) | Language design plan (syntax evolution) |
| [`docs/idea.txt`](./docs/idea.txt) | Original conception notes |

See also [`ROADMAP.md`](./ROADMAP.md) for the build roadmap.

---

## 15. Why Insanity Has No Custom IR

Insanity lowers its AST **directly to LLVM IR** (via inkwell) — there is no hand-rolled intermediate representation in between. This is a deliberate design decision, not a missing feature:

- **Battle-tested codegen.** LLVM is a production-grade backend used by Rust, Clang, Zig, and Swift. Reusing it means Insanity inherits mature instruction selection, register allocation, and future architecture support for free, instead of re-inventing a compiler backend.
- **Kernel-ready freestanding output.** The compiler can emit a plain object file (`--freestanding`) that links with `ld` and a custom linker script — this is exactly how the x86-64 kernel in `docs/KERNEL.md` is built and booted (GRUB multiboot2 + QEMU PVH).
- **Inspectable and debuggable.** LLVM IR is a real, readable format: `insane emit-ir <file>` dumps exactly what machine code will be produced, which is invaluable when debugging a kernel with no OS underneath.

The trade-off is accepted knowingly: a custom IR is only justified when you need target-independent, multi-pass optimizations designed in-house, or when rewriting the compiler in Insanity itself (self-hosting). At that point the IR would be a data structure *inside* Insanity — but for writing kernels, LLVM IR as a backend is fully sufficient.

---

*Insanity — because manual memory management in a modern language is both insane and liberating.*
