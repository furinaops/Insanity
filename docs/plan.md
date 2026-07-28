# Insanity Language — Plan

## Philosophy
Compiled, statically typed, low-level language with minimal syntax and bare-metal performance. No garbage collector — full manual memory management. Prioritizes brevity and readability over ceremony.

---

## 1. Entry Point

```ini
ini main() {
  // program starts here
}
```

`ini` initialises the program. No `ini main()` = no entry point = compile error.

---

## 2. Variables

Declared with `set` inside a `var type(static)` or `var type(dynamic)` block.

```ini
ini main() {
  var type(static) {
    set x: int = 10;
    set y: str = "hello";
  }

  var type(dynamic) {
    set ptr: mem;
  }
}
```

- `static` variables have fixed size known at compile time (stored on stack).
- `dynamic` variables can have memory allocated to them at runtime (stored on heap).
- Syntax: `set name: type = value;` — the `{}` from the original idea is replaced with `: type` for clarity, keeping the `set` keyword.

---

## 3. Print

```ini
print("whatever");  // exact Python-style print, built into the language
print("value: ", x);
```

Implemented as a compiler intrinsic that wraps the `io` library under the hood.

---

## 4. Control Flow

```ini
if [condition] (
  // runs if true
)

if else [condition] (
  // runs if first was false and this is true
)

else (
  // runs if all above false
)
```

- `[]` holds the condition (handy on keyboard).
- `()` holds the code block (visually pairs with `[]`).
- Every statement inside must end with `;`.

---

## 5. Memory Management

Only `dynamic` variables can have memory allocated to them.

```ini
mem alloc << x >> 100 B;    // 100 bytes
mem alloc << x >> 1 M;      // 1 megabyte
mem alloc << x >> 512 K;    // 512 kilobytes
```

- `mem alloc` — allocate memory.
- `<< var >>` — target variable.
- Number + unit (`B`, `K`, `M`, `G`) — size.

Freeing:

```ini
!mem free << all;          // free all allocated memory
!mem free << x;            // free x
!mem free << x << y;       // free x then y
!mem free << y << x;       // free y then x
```

Order of `<<` matters — memory is freed in that sequence.

---

## 6. The `!` Priority Operator

Prefix any statement with `!` to mark it as **high priority**. This tells the compiler:

- For memory operations (`!mem free`): free this before any non-`!` operations (prevent use-after-free).
- For general code: hint to the optimizer to prioritise this path (e.g. inline, reduce register pressure).
- `!` can be stacked: `!!` = critical priority.

```ini
!mem free << x;     // free x before other cleanup
!!mem free << all;  // critical — free everything immediately
```

---

## 7. Standard Libraries

Only two, keeping it minimal.

### `io` — Input / Output

Replaces iostream (which is too C++-specific to borrow). Written in C, statically linked.

- `print(...)` — built-in alias for `io.print(...)`
- `io.read(type)` — read input
- `io.open(path, mode)` → file handle
- `io.close(handle)`
- `io.write(handle, data)`
- `io.readln()` → string

No reinventing the wheel — wraps POSIX/libc syscalls internally.

### `mem` — Memory Management

Planned library providing higher-level helpers on top of the built-in `mem alloc`/`mem free`:

- `mem.pool(size)` — pre-allocate a pool
- `mem.realloc(ptr, new_size)` — resize
- `mem.copy(dst, src, size)` — raw copy
- `mem.zero(ptr, size)` — zero out

Built-in `mem alloc`/`mem free` are language keywords; everything else lives in this library.

---

## 8. Full Example

```ini
ini main() {
  print("hello from Insanity");

  var type(static) {
    set count: int = 5;
    set name: str = "world";
  }

  var type(dynamic) {
    set buf: mem;
  }

  mem alloc << buf << 256 B;

  if [count > 0] (
    print("count is positive");
  )
  else (
    print("count is zero or negative");
  )

  !mem free << buf;
}
```

---

## 9. Implementation Roadmap

1. **Lexer** — tokenise the source into tokens (`ini`, `set`, `if`, `mem alloc`, identifiers, literals, operators, etc.)
2. **Parser** — build an AST from tokens
3. **Semantic analysis** — type checking, scoping, verify `mem alloc` only on dynamic vars
4. **Code generation** — target LLVM IR (reuse LLVM backend for native optimisation)
5. **Standard libraries** — write `io` (C bindings) and `mem` (built on top of `malloc`/`free`)
6. **Self-hosting** — eventually write the Insanity compiler in Insanity itself

**Tech stack recommendation:** C or Rust for the compiler frontend, LLVM for the backend.

---

## Key Differences from Original Idea

| Original | Updated | Why |
|---|---|---|
| `set x{}` (empty braces) | `set x: int = value;` | `{}` was a placeholder; types are required for static typing |
| `var type(static/dynamic)` same | Kept but with clearer semantics | Static = stack, Dynamic = heap — no conflating with type system |
| `iostream` as std lib | `io` library wrapping libc | iostream is C++-specific and can't be reused without full C++ compat |
| `!` operator undefined | Defined as priority hint | Compiler needs concrete semantics to do anything with it |
| `mem alloc << x >> '100M'` | `mem alloc << x >> 100 M;` | Quotes removed, space-separated for parser clarity |
