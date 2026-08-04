# Insanity Custom IR — Design Document

Status: **in development** (branch `feat/custom-llvm-ir`)

This document defines the Insanity **custom IR**: a target-independent
intermediate representation designed in-house, implemented in **C++**, that
lowers to LLVM IR through the LLVM C++ API.

It supersedes the earlier position in `README.md` ("Why Insanity Has No Custom
IR", since removed) for this branch: the kernel work proved that an in-house IR
layer is justified for the multi-pass analysis and tooling (reading, rewriting,
optimizing) that comes next, while LLVM remains the machine-code backend.

---

## 1. Motivation

The Rust compiler currently lowers the validated AST **directly** to LLVM IR via
`inkwell` (`compiler/src/codegen.rs`). That couples the front-end to LLVM and
offers no place to hang passes that do not need LLVM (constant folding, memory
allocation analysis for the `!priority` feature, `mem free` coalescing, a
"print IR" debugging surface that is Insanity-shaped rather than LLVM-shaped).

The custom IR is a **typed, high-level IR** that mirrors the validated AST, plus
a C++ backend that translates it to LLVM IR. Pipeline:

```
source.insanity
   │  lexer / parser / sema            (Rust, unchanged)
   ▼
validated AST
   │  ir_emit.rs (Rust)  --emit-custom-ir
   ▼
insanity IR  (.insanity-ir text)
   │  insanity-ir (C++)   ir parser + passes
   ▼
LLVM IR  (via LLVM C++ API)
   │  target machine
   ▼
.o object file
   │  cc / ld link            (unchanged)
   ▼
native executable / kernel image
```

## 2. Why C++

- The LLVM **C++ API** is the reference implementation of the IR builder; it has
  no feature lag versus `inkwell` (the Rust bindings used today).
- Enables use of LLVM's own pass manager (`llvm::legacy::PassManager`,
  `llvm::FunctionPassManager`) and in-tree analyses directly.
- The IR layer is a single freestanding binary (`insanity-ir`) linked against
  LLVM via the CMake `LLVM` target (resolves to `libLLVM-22.so` on
  apt.llvm.org installs), invoked by the Rust driver. No rewrite of the Rust
  front-end is required: the emitter is a new ~580-line module.

## 3. Format Overview

The IR is **textual**, line/token based, and **fully typed**: every expression
carries its resolved result type, so the C++ backend never re-infers types. This
is what makes the IR a real representation — it is stable, inspectable,
diffable, and re-usable without the front-end.

Token kinds: identifiers, integers (decimal + `0x`), floats, double-quoted
strings (with `\n \r \t \0 \\ \" \xNN` escapes), and a fixed punctuation set.
`//` line comments and blank lines are ignored.

```
; a program
module <name>
freestanding <true | false>

; structs
type <Name> [packed] { field <fname> <ty> ... }

; globals
global <name> : <ty> [= <expr>] [section "<s>"] [align <n>] [used] ;

; functions
fun <name> ( [param <p> : <ty>]... ) : <ty> [interrupt|naked|section "<s>"|used] { <stmt>... }
```

## 4. Types

```
<ty> := int | i8 | i16 | i32 | i64 | u8 | u16 | u32 | u64 | usize
      | float | f32 | f64
      | str | bool | char | mem | void
      | ptr <ty>
      | ptrvolatile <ty>
      | struct <Name>
      | array <ty> <count>
```

LLVM mapping (identical to the existing `codegen.rs::llvm_type`):

| IR type | LLVM type |
|---------|-----------|
| `int`, `i32`, `u32` | `i32` |
| `i8`, `u8`, `char` | `i8` |
| `i16`, `u16` | `i16` |
| `i64`, `u64`, `usize` | `i64` |
| `float`, `f32` | `f32` |
| `f64` | `f64` |
| `bool` | `i32` (stored) |
| `str`, `mem`, `ptr _`, `ptrvolatile _` | opaque `ptr` |
| `struct Name` | named `struct` type |
| `array T N` | `[N x T]` |

## 5. Expressions

Every expression is emitted in prefix form followed by `: <ty>` (its resolved
result type):

```
intlit   <i64>            : int
floatlit <f64>            : float
strlit   "<s>"            : str
boollit  <true|false>     : bool
ident    <name>           : <ty>
addr     <expr>           : ptr <pointee>
deref    <expr>           : <pointee>
not      <expr>           : <ty>
bnot     <expr>           : <ty>
field    <expr> <fname>   : <fieldty>
index    <expr> <idx>     : <elemty>
cast     <expr> <ty>      : <ty>
sizeof   <ty>             : usize
call     <name> ( <expr>, ... ) : <retty>
binop    <op> <lhs> <rhs> : <ty>
```

`<op>`: `add sub mul div rem eq neq lt gt le ge and or band bor bxor shl shr`.

Result-type rules (mirror `sema.rs::infer_type`):

- Arithmetic: `int` family → lhs int type; any `float` → float operand type;
  `str` concat → `str`; otherwise `void`.
- Comparison/logical (`eq neq lt gt le ge and or`): `bool` (stored as `i32`).
- Bitwise/shifts: `int` family → lhs int type; otherwise `void`.
- `call` result = the called function's declared return type.
- `intlit`/`floatlit` literals keep the language types `int`/`float`; the
  backend preserves the current codegen behavior of emitting integer literals
  as `i64` and widening/unifying at use sites.

## 6. Statements

```
var    <name> : <ty> <static|dynamic> [= <expr>] ;        ; variable / storage class
print  ( <expr>, ... ) ;
if     ( <expr> ) <block> [else <stmt-tail>]              ; else-if chains recurse
block  { <stmt>* }
return [<expr>] ;
assign <lvalue-expr> = <expr> ;
asm    [volatile] ( "<code>" ) [ : <outs> ] [ : <ins> ]
while  ( <expr> ) <block>
loop   <block>
break  ;
memalloc <ident> <expr> [B|K|M|G] ;
memfree  [!]* < <ident>, ... > ;
expr   <expr> ;

<block>  := { <stmt>* }
<operand> := "<constraint>" ( <expr> )
```

`var` carries the storage class (`static`/`dynamic`) so the backend can (a) null
initialize `mem` slots in dynamic blocks and (b) implement `mem free <<all>>`.

`asm` operand syntax matches the AST: `"={al}" (result)` for outputs,
`"{dx}" (port)` for inputs, GCC constraint style. The backend reuses the exact
`translate_asm_string` algorithm from `codegen.rs` to convert `%N` → `$N` and
`%<mod>N` → `${N:<mod>}` for LLVM inline asm.

## 7. C++ Backend (`insanity-ir`)

Binary: `insanity-ir` (built by CMake in `ir/`).

```
usage: insanity-ir [--emit-llvm <file>] [--emit-obj <file>] [--freestanding] <input.insanity-ir>
```

1. Tokenize + parse the text IR into C++ data structures.
2. **Lower** to LLVM IR using `llvm::IRBuilder<>`, faithfully porting
   `compiler/src/codegen.rs`:
   - opaque struct types, then bodies (packed support),
   - globals (`section`/`align`/`used`, zero-init when absent),
   - extern `printf` / `malloc` / `free` (skipped in `--freestanding`),
   - per-function entry `alloca`s, parameter slots, scoped variable maps,
   - `print` → vararg `printf` with `%d` / `%f` / `%s`,
   - `if`/`else if`/`else` three-block lowering (`then`/`else`/`merge`),
   - `while` / `loop` / `break` via `cond`/`body`/`exit` blocks and a loop-exit
     stack,
   - `mem alloc` → `malloc(size*unit)` (zext to `i64`), `mem free` → `free`,
   - struct field GEPs, array indexing (two-index GEP for arrays, one-index for
     pointers), pointer arithmetic, casts, `sizeof`,
   - `asm`/`asm volatile` inline asm (`llvm::InlineAsm`) with outputs stored
     back through target pointers and int narrowing/extending to the target
     type,
   - default `ret 0` at function end when not terminated.
3. `llvm::verifyModule`, then emit an object file with a native
   `llvm::TargetMachine` (or print textual LLVM IR with `--emit-llvm`).

## 8. Rust Emitter (`compiler/src/ir_emit.rs`)

New module that walks the validated `ast::Program` and prints the IR text. It
maintains the same symbol/struct tables `sema.rs` does so it can emit the
resolved result types. Driver wiring in `main.rs`:

```
--emit-custom-ir <file>    ; dump the custom IR text and stop (debugging/tooling)
ir lower <file> [-o <out>] ; lower level-1 IR (.insanity or .insanity-ir) to
                           ; level-2 LLVM IR text via `insanity-ir --emit-llvm`
--backend cpp              ; emit custom IR to a temp file, run `insanity-ir`,
                           ; then link exactly as today (freestanding or hosted)
```

## 9. Verification Strategy

- Every `tests/*.insanity` and every `lib/*` builds freestanding via the C++
  backend (mirrors `docs/KERNEL.md` §11).
- For representative programs, `insane emit-ir` (inkwell) and
  `insanity-ir --emit-llvm` outputs are diffed to catch lowering drift.
- The kernel boots under QEMU (PVH + GRUB multiboot2) with the C++-generated
  object file.
