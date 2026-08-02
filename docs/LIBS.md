# Insanity Library Reference

A deep reference to every library shipped with Insanity. These are the building blocks of the kernel and, increasingly, of freestanding programs. They live under `lib/` and are written entirely in Insanity.

---

## Table of Contents

1. [How to Use Libraries](#1-how-to-use-libraries)
2. [Naming Convention](#2-naming-convention)
3. [`std/` — Core](#3-std--core)
   - [std/io — Port I/O, MMIO, serial](#stdio--port-io-mmio-serial)
   - [std/mem — Memory operations and heap](#stdmem--memory-operations-and-heap)
   - [std/types — Unit constants and alignment](#stdtypes--unit-constants-and-alignment)
   - [std/math — Math utilities](#stdmath--math-utilities)
   - [std/fmt — Number formatting](#stdfmt--number-formatting)
   - [std/debug — Panic, QEMU exit, breakpoints](#stddebug--panic-qemu-exit-breakpoints)
   - [std/cpu — Control registers, MSRs, TLB](#stdcpu--control-registers-msrs-tlb)
   - [std/gdt — Global Descriptor Table](#stdgdt--global-descriptor-table)
   - [std/intr — Interrupts and the IDT](#stdintr--interrupts-and-the-idt)
   - [std/time — PIT 8254 timers](#stdtime--pit-8254-timers)
   - [std/pci — PCI config space](#stdpci--pci-config-space)
   - [std/fb — Framebuffer graphics](#stdfb--framebuffer-graphics)
   - [std/smp — Spinlocks and atomics](#stdsmp--spinlocks-and-atomics)
   - [std/syscall — System call ABI](#stdsyscall--system-call-abi)
   - [std/task — Cooperative scheduler](#stdtask--cooperative-scheduler)
   - [std/elf — ELF64 loader](#stdelf--elf64-loader)
   - [std/acpi — ACPI table discovery](#stdacpi--acpi-table-discovery)
4. [`arch/` — CPU Architectures](#4-arch--cpu-architectures)
   - [arch/x86_64](#archx86_64)
   - [arch/arm64](#archarm64)
   - [arch/riscv](#archriscv)
5. [`dev/` — Device Drivers and Model](#5-dev--device-drivers-and-model)
   - [dev/uart — 16550 UART](#devuart--16550-uart)
   - [dev/framework — Bus/device/driver model](#devframework--busdevicedriver-model)
6. [`ds/` — Data Structures](#6-ds--data-structures)
   - [ds/list — Singly linked list](#dslist--singly-linked-list)
   - [ds/ringbuf — Ring buffer](#dsringbuf--ring-buffer)
   - [ds/bitmap — Bitmap](#dsbitmap--bitmap)
   - [ds/hashmap — Hash map](#dshashmap--hash-map)
7. [`fs/` — Filesystems](#7-fs--filesystems)
   - [fs/vfs — Virtual filesystem](#fsvfs--virtual-filesystem)
8. [`net/` — Networking](#8-net--networking)
   - [net/core — Addressing, endianness, checksums](#netcore--addressing-endianness-checksums)
9. [`kern/` — Kernel Core](#9-kern--kernel-core)
   - [kern/init — Kernel init and info](#kerninit--kernel-init-and-info)
   - [kern/version — Version strings](#kernversion--version-strings)
10. [Status Legend](#10-status-legend)

---

## 1. How to Use Libraries

Import a library with a `use` statement pointing at its path **without** the `.insanity` extension:

```insanity
use "std/io";
use "ds/list";

fun _start(): void {
    std_io_outb(0x3F8, 0x41);   // 'A' to COM1
}
```

Every library must be reachable on disk relative to the *current working directory* (the path is resolved directly, so run the compiler from the repo root, e.g. `lib/std/io.insanity`).

All functions are **freestanding** — they never touch libc, never allocate, and never print without being told to (each function takes the port/address it should talk to).

---

## 2. Naming Convention

Symbols are globally mangled as `<dir>_<file>_<item>`:

- `<dir>` — the parent folder of the file (`std`, `arch`, `dev`, `ds`, `fs`, `kern`, `net`).
- `<file>` — the library file name.
- `<item>` — the function or struct name.

Examples:

| `use` path | Item | Mangled name |
|------------|------|--------------|
| `"std/io"` | `com_init` | `std_io_com_init` |
| `"std/mem"` | `kalloc` | `std_mem_kalloc` |
| `"ds/list"` | `list_push` | `ds_list_list_push` |
| `"ds/list"` | struct `list_node` | `ds_list_list_node` |
| `"std/smp"` | struct `spinlock` | `std_smp_spinlock` |
| `"arch/x86_64"` | `cpuid_ebx` | `arch_x86_64_cpuid_ebx` |

Because the *whole path* is flattened, deeper paths get longer prefixes (`arch_x86_64_…`).

> **Status legend:** functions marked ⚠️ are implemented but stubbed/incomplete; ✅ are fully implemented.

---

## 3. `std/` — Core

### std/io — Port I/O, MMIO, serial

> `use "std/io";`

The foundation of all hardware interaction on x86. Raw port I/O, memory-mapped I/O, and a 16550-compatible COM/serial driver.

**Port I/O**

- `fun inb(port: u16): u8` — read one byte from an I/O port (`inb`).
- `fun inw(port: u16): u16` — read one word (16-bit) from a port (`inw`).
- `fun inl(port: u16): u32` — read one double-word (32-bit) from a port (`inl`).
- `fun outb(port: u16, val: u8): void` — write one byte to a port (`outb`).
- `fun outw(port: u16, val: u16): void` — write one word to a port (`outw`).
- `fun outl(port: u16, val: u32): void` — write one double-word to a port (`outl`).

All are thin `asm volatile` wrappers using the `{dx}`/`{al}`/`{ax}`/`{eax}` constraints. The port address lives in `DX`, the data in the accumulator — this is exactly what real x86 port I/O requires.

**MMIO helpers** — read/write typed values through `*volatile` pointers so the compiler never optimizes away accesses:

- `fun mmio_read8(addr: *volatile u8): u8`
- `fun mmio_write8(addr: *volatile u8, val: u8): void`
- `fun mmio_read16(addr: *volatile u16): u16`
- `fun mmio_write16(addr: *volatile u16, val: u16): void`
- `fun mmio_read32(addr: *volatile u32): u32`
- `fun mmio_write32(addr: *volatile u32, val: u32): void`

**Serial / COM ports** (16450/16550 UART at a base port, typically `0x3F8` = COM1):

- `fun com_init(port: u16): void` — program the UART: disable interrupts, set DLAB to load the 115200 baud divisor (`0x03` → 38400 baud at 1.8432 MHz), 8N1 framing, enable FIFO, set modem-control lines. Safe to call more than once.
- `fun com_putchar(port: u16, c: u8): void` — busy-wait until the transmit-holding register is empty (LSR bit 5), then write the byte.
- `fun com_puts(port: u16, s: *u8): void` — print a NUL-terminated string, one char at a time.
- `fun com_getchar(port: u16): u8` — busy-wait until receive data is available (LSR bit 0), then return the byte.
- `fun com_is_transmit_empty(port: u16): bool` — non-blocking check of LSR bit 5.

**Usage in the kernel:** `com_init(0x3F8)`, then `com_puts(0x3F8, "…")` gives serial console output visible in QEMU with `-serial stdio`.

---

### std/mem — Memory operations and heap

> `use "std/mem";`

Byte-level memory primitives plus a small kernel bump allocator.

**Classic operations** (operate on raw bytes; the 4 KiB copy that beats the compiler into calling these comes later — today they are simple loops):

- `fun memcpy(dst: *u8, src: *u8, n: usize): *u8` — copy `n` bytes forward; returns `dst` past the end (like `memcpy`).
- `fun memset(ptr: *u8, val: u8, n: usize): *u8` — fill `n` bytes with `val`; returns `ptr`.
- `fun memcmp(a: *u8, b: *u8, n: usize): int` — byte compare; returns the difference of the first differing bytes, or 0 if equal.
- `fun memmove(dst: *u8, src: *u8, n: usize): *u8` — handles overlapping ranges: copies forward if `dst < src`, otherwise copies backward from the tail.
- `fun memzero(ptr: *u8, n: usize): void` — `memset(ptr, 0, n)`.

**Kernel heap (bump allocator):**

Global state:

- `set heap_mem: [u8; 65536]` — a 64 KiB static arena (sits in `.bss`).
- `set heap_offset: usize` — current allocation cursor.

- `fun kalloc(size: usize): *u8` ✅ — bump-allocates `size` bytes, rounded up to an 8-byte boundary, and returns a pointer into `heap_mem`. ⚠️ No free/reuse; the arena is exhausted by the time `heap_offset` reaches 65536.
- `fun kfree(ptr: *u8): void` ⚠️ — **no-op**. Freed memory is not returned to the arena. A real free-list allocator (or a physical page allocator) replaces this later.

**Used by:** `ds/list`, `ds/ringbuf`, `ds/bitmap`, `ds/hashmap`, `dev/framework`, `fs/vfs`, `std/task`, `kern/init`.

---

### std/types — Unit constants and alignment

> `use "std/types";`

Compile-time-style constants and integer alignment math. These are functions because Insanity has no const-expressions for globals yet.

- `fun KIB(): usize` — 1024
- `fun MIB(): usize` — 1,048,576
- `fun GIB(): usize` — 1,073,741,824
- `fun NULL(): usize` — 0 (portable way to write a null pointer as an integer)
- `fun is_aligned(addr: usize, alignment: usize): bool` — `addr % alignment == 0`.
- `fun align_up(addr: usize, alignment: usize): usize` — round `addr` up to the next multiple of `alignment`.
- `fun align_down(addr: usize, alignment: usize): usize` — round `addr` down to the previous multiple of `alignment`.

---

### std/math — Math utilities

> `use "std/math";`

Integer-only helpers (no floating point):

- `fun abs(x: i64): i64` — absolute value.
- `fun min(a: i64, b: i64): i64` — smaller of two.
- `fun max(a: i64, b: i64): i64` — larger of two.
- `fun clamp(val: i64, lo: i64, hi: i64): i64` — clamp `val` into `[lo, hi]`.
- `fun div_round_up(x: u64, y: u64): u64` — ceiling division.
- `fun align_up(x: u64, alignment: u64): u64` — round up (u64 flavor).
- `fun align_down(x: u64, alignment: u64): u64` — round down (u64 flavor).
- `fun is_power_of_two(x: u64): int` — 1 if `x` is a power of two (or 1), else 0. (0 returns 0.)
- `fun log2(x: u64): u32` — floor log base 2 (via repeated division).
- `fun pow(base: u64, exp: u64): u64` — integer exponentiation.

Note: `log2` and `is_power_of_two` are loop-based, not bit-twiddling; fine for setup code.

---

### std/fmt — Number formatting

> `use "std/fmt";`

Convert integers to NUL-terminated strings.

- `fun utoa(val: u64, buf: *u8, base: u32): *u8` ✅ — unsigned conversion. Produces digits least-significant-first into `buf`, NUL-terminates, then reverses in place. `base` supports at least 2–16 (digits above 9 use `'A'`–`'F'`). Returns a pointer to the end (the NUL), like a cursor. Caller must provide a buffer large enough (e.g. `[u8; 12]` for a 32-bit hex number).
- `fun itoa(val: i64, buf: *u8, base: u32): *u8` — signed variant; writes a leading `-` and converts the magnitude.
- `fun hexdump(addr: *u8, len: u32): void` ⚠️ — walks the buffer but **prints nothing** yet. Intended to dump bytes to the console; not finished.

**Used by the kernel** to print `mb_info=<hex>`: `utoa(mb_info as u64, &buf, 16)`.

---

### std/debug — Panic, QEMU exit, breakpoints

> `use "std/debug";`

Bare-metal debugging aids.

- `fun panic(msg: *u8): void` ⚠️ — `cli`, then an infinite `hlt` loop. ⚠️ The message is accepted but **not printed** — the console isn't wired up at panic time yet. (Plan: print to serial + dump registers.)
- `fun qemu_exit(code: u32): void` ✅ — writes `code` to the QEMU *isa-debug-exit* device port `0xF4`. With `-device isa-debug-exit,iobase=0xf4`, QEMU shuts down and reports `(code << 1) | 1` as its exit status — so `qemu_exit(0)` → QEMU exits with status 1. This is how the kernel signals a clean end of a test run.
- `fun bochs_break(): void` — executes `xchg %bx, %bx`, the magic instruction Bochs internal debugger breaks on.

---

### std/cpu — Control registers, MSRs, TLB

> `use "std/cpu";`

Full access to CPU state on x86-64.

- `fun halt(): void` — `hlt`.
- `fun pause(): void` — `pause` (good for spin loops).
- `fun cli(): void` — clear IF.
- `fun sti(): void` — set IF.
- `fun nop(): void` — `nop`.

**Control registers:**

- `fun read_cr0(): u64` / `fun write_cr0(val: u64): void`
- `fun read_cr2(): u64` — the page-fault linear address (read-only in practice).
- `fun read_cr3(): u64` / `fun write_cr3(val: u64): void` — current page-table root.
- `fun read_cr4(): u64` / `fun write_cr4(val: u64): void`

**Model-Specific Registers:**

- `fun read_msr(msr: u32): u64` — `rdmsr`; combines `EAX:EDX` into a `u64`.
- `fun write_msr(msr: u32, val: u64): void` — `wrmsr`; splits the value into `EAX:EDX`.

**TLB management:**

- `fun invlpg(addr: *void): void` — invalidate a single page.
- `fun tlb_flush(): void` — reload `CR3` to flush the whole TLB.

**Interrupt-flag save/restore** (for critical sections):

- `fun intr_save(): u64` — `pushfq; pop rax`; returns the saved RFLAGS.
- `fun intr_restore(flags: u64): void` — `push rax; popfq`.

---

### std/gdt — Global Descriptor Table

> `use "std/gdt";`

64-bit GDT management. The kernel loads this right after the bootstrap jumps into long mode.

Structs:

- `gdt_entry` — the classic 8-byte descriptor: `limit_low:u16, base_low:u16, base_mid:u8, access:u8, granularity:u8, base_high:u8`.
- `gdtr` — the `lgdt` operand: `limit:u16, base:u64`.

Global state:

- `set gdt_table: [gdt_entry; 6]`
- `set gdt_desc: gdtr`

Functions:

- `fun gdt_set_entry(i: u32, base: u32, limit: u32, access: u8, granularity: u8): void` — fill descriptor `i` by slicing `base`/`limit` into the bitfields. `granularity` must be shifted left 4 (`0xA` for 64-bit code, `0xC` for data).
- `fun gdt_load(desc: *gdtr): void` — `lgdt (%rax)`.
- `fun gdt_init(): void` ✅ — builds a usable flat GDT:
  - 0: null
  - 1: kernel code — base 0, limit `0xFFFFF`, access `0x9A` (code, present, L-bit via gran `0xA`)
  - 2: kernel data — access `0x92`, gran `0xC`
  - 3: user code — access `0xFA`, gran `0xA`
  - 4: user data — access `0xF2`, gran `0xC`
  - then loads it. **Note:** descriptor 5 is reserved for the TSS.
- `fun tss_load(sel: u16): void` ⚠️ — `ltrw %0`; loads a TSS selector. ⚠️ No TSS is actually built/populated yet (needed for IST + ring switching).

---

### std/intr — Interrupts and the IDT

> `use "std/intr";`

Interrupt descriptor table handling.

Structs:

- `idt_entry` — 16-byte 64-bit IDT entry: `offset_low:u16, selector:u16, ist:u8, type_attr:u8, offset_mid:u16, offset_high:u32`.
- `idtr` — the `lidt` operand: `limit:u16, base:u64`.

Global state:

- `set idt_table: [idt_entry; 256]`
- `set idt_desc: idtr`

Functions:

- `fun cli(): void` / `fun sti(): void` — interrupt flag control.
- `fun idt_set_entry(i: u32, offset: u64, selector: u16, type_attr: u8): void` — fill entry `i` with a handler address. `ist` is left 0. A typical `type_attr` is `0x8E` (interrupt gate, present).
- `fun idt_load(desc: *idtr): void` — `lidt (%rax)`.
- `fun idt_init(): void` ✅ — sizes the IDT to 256×16 bytes and loads it. ⚠️ Entries are **not populated** yet — no handlers are wired, so any exception/IRQ currently causes a triple-fault. Wiring handlers is the next interrupt milestone.

---

### std/time — PIT 8254 timers

> `use "std/time";`

The legacy 8254 Programmable Interval Timer.

- `fun outb(port: u16, val: u8): void` / `fun inb(port: u16): u8` — local port-I/O helpers (duplicated here to keep the library self-contained).
- `fun pit_read_count(): u16` — latch and read the current countdown value of channel 0.
- `fun pit_init(freq: u32): void` — program channel 0 in rate-generator mode (`0x36`) with divisor `1193182 / freq`. E.g. `pit_init(100)` → ~100 Hz IRQ0.

⚠️ No IRQ handler is attached yet; the PIT is programmed but nothing services it.

---

### std/pci — PCI config space

> `use "std/pci";`

Access PCI configuration space through the legacy `0xCF8`/`0xCFC` mechanism.

- `fun outl(port: u16, val: u32): void` / `fun inl(port: u16): u32` — 32-bit port I/O helpers.
- `fun pci_read_config(bus: u8, slot: u8, func: u8, offset: u8): u32` — build the CONFIG_ADDRESS (enable bit 31 + bus/slot/func/offset), write to `0xCF8`, read `0xCFC`. `offset` is masked to `& 0xFC` (dword-aligned).
- `fun pci_write_config(bus: u8, slot: u8, func: u8, offset: u8, val: u32): void` — write `val` to `0xCFC`.
- `fun pci_scan(): void` ⚠️ — **empty stub**. Enumeration (walking buses, reading vendor/device IDs, matching drivers) is not implemented.

---

### std/fb — Framebuffer graphics

> `use "std/fb";`

Simple linear framebuffer drawing, assuming 32-bit-per-pixel packed `[u8; 4]` pixels.

- `fun fb_clear(addr: *u32, w: u32, h: u32, color: u32): void` — fill every pixel with `color`.
- `fun fb_fill_rect(addr: *u32, width: u32, x: u32, y: u32, w: u32, h: u32, color: u32): void` — fill a rectangle at `(x, y)` sized `w×h`; `width` is the stride in pixels (so the caller handles row padding). No clipping or text yet.

---

### std/smp — Spinlocks and atomics

> `use "std/smp";`

Synchronization primitives for multi-processor operation.

Struct: `spinlock { locked: u8 }`

**Basic spinlock:**

- `fun spin_init(lock: *spinlock): void` — unlocked.
- `fun spin_acquire(lock: *spinlock): void` — busy-wait with `pause` until free, then set.
- `fun spin_try_acquire(lock: *spinlock): int` — non-blocking: 1 if acquired, 0 otherwise.
- `fun spin_release(lock: *spinlock): void` — clear.
- ⚠️ The acquire/release loop is **not atomic** — it is a test-and-set without a `lock xchg`, fine for a single CPU but racy on real SMP.

**IRQ-safe spinlocks:**

- `fun spin_irq_save(): u64` — `pushfq/pop rax` then `cli`; returns saved flags.
- `fun spin_irq_restore(flags: u64): void` — `push rax/popfq`.
- `fun spin_lock_irq(lock: *spinlock): u64` — save flags + disable interrupts + acquire.
- `fun spin_unlock_irq(lock: *spinlock, flags: u64): void` — release + restore flags.

**Atomics (32-bit, `lock`-prefixed):**

- `fun atomic_add(ptr: *volatile u32, val: u32): u32` — `lock xaddl`; returns the **old** value.
- `fun atomic_inc(ptr: *volatile u32): u32` — returns the new value (`old + 1`).
- `fun atomic_dec(ptr: *volatile u32): u32` — returns the new value (`old − 1`).
- `fun atomic_cmpxchg(ptr: *volatile u32, expected: u32, desired: u32): u32` — `lock cmpxchgl`; returns the old value (compare with `expected` to learn if it succeeded).
- `fun atomic_exchange(ptr: *volatile u32, value: u32): u32` — `lock xchgl`; returns the old value.

---

### std/syscall — System call ABI

> `use "std/syscall";`

The raw x86-64 `syscall` instruction interface (Linux-style register ABI).

Struct: `syscall_args { number, arg1…arg5: u64 }` — a convenient bundle; note the function helpers below don't actually use it yet.

- `fun syscall_enter(num: u64, arg1: u64, arg2: u64, arg3: u64): u64` — `syscall` with `rax=num, rdi/rsi/rdx = arg1..3`; returns `rax`.
- `fun syscall_enter5(num, arg1, arg2, arg3, arg4, arg5): u64` — same, adding `r10 = arg4, r8 = arg5`.
- `fun syscall_exit(code: u64): void` — `syscall` with `num = 60` (exit), `rdi = code`. Convenient for freestanding user programs.
- `fun syscall_write(fd: u64, buf: *u8, len: u64): u64` — `syscall` number 1 (write).

⚠️ These only *issue* the instruction; they assume the CPU has been set up for syscalls (MSRs `STAR`/`LSTAR`/`SFMASK`). The kernel hasn't configured those yet — the functions are ready for user mode.

---

### std/task — Cooperative scheduler

> `use "std/task";` *(depends on `ds/list`, `std/mem`)*

A minimal cooperative, round-robin task manager.

Struct: `task { pid: u32, state: u32, stack: *u8, entry: *u8, arg: *u8 }`

Global state:

- `set task_queue: *ds_list_list_node`
- `set next_pid: u32 = 1`
- `set current_task: *task`

Functions:

- `fun sched_init(): void` — create an empty queue, no current task.
- `fun sched_create(entry: *u8, stack: *u8, arg: *u8): *task` — allocate a `task` from the bump heap, assign the next PID, push it onto the queue.
- `fun sched_current(): *task` — the running task (or 0).
- `fun sched_pid(): u32` — PID of the running task (0 if none).
- `fun sched_yield(): void` — pop the front, make it current, push it to the back (simple round-robin hand-off).
- `fun sched_remove(t: *task): void` — remove a task by pointer.
- `fun sched_count(): u32` — walk the queue and count.
- `fun sched_wakeup(t: *task): void` — reset a task's state to 0.

⚠️ **No context switch exists.** `sched_yield` reorders the queue but never saves/restores registers or switches stacks — tasks don't actually execute concurrently. A real switch (saving callee-saved regs, switching RSP, TSS/IST) is future work.

---

### std/elf — ELF64 loader

> `use "std/elf";`

Parse and load ELF64 executable images (for modules and future processes).

Structs:

- `elf_header` — the full 64-byte ELF64 header (`e_entry`, `e_phoff`, `e_phentsize`, `e_phnum`, …).
- `elf_program_header` — 56-byte program header (`p_type`, `p_offset`, `p_vaddr`, `p_filesz`, `p_memsz`, …).

Functions:

- `fun elf_is_valid(buf: *u8): int` — 1 if the magic `\x7FELF` matches.
- `fun elf_is_64bit(buf: *u8): int` — 1 if EI_CLASS is 2 (ELFCLASS64).
- `fun elf_get_entry(buf: *u8): *u8` — the image's entry point.
- `fun elf_load_segments(buf: *u8, load_offset: u64): u64` — iterate program headers; for each `PT_LOAD` (`p_type == 1`), copy `p_filesz` bytes from the file to `vaddr + load_offset`, zero-fill up to `p_memsz` (`.bss`). Returns `e_entry` (relative to `load_offset`).
- ⚠️ Assumes the destination memory is already mapped; a VMM is required before this is usable.

---

### std/acpi — ACPI table discovery

> `use "std/acpi";`

Locate ACPI tables — the gateway to APIC, timer, and power info.

Structs:

- `rsdp` — Root System Description Pointer (`signature[8]`, `checksum`, `oem_id[6]`, `revision`, `rsdt_address:u32`, `xsdt_address:u64`).
- `sdt_header` — common System Description Table Header (`signature[4]`, `length`, `revision`, `checksum`, OEM fields, creator fields).

Functions:

- `fun acpi_find_rsdp(): *rsdp` — scan physical memory `0xE0000..0x100000` in 16-byte steps looking for the `"RSD PTR "` signature.
- `fun acpi_checksum(buf: *u8, length: u32): u8` — sum all bytes, return `sum & 0xFF` (a valid table should yield 0). ⚠️ Implemented but not yet called by the discovery paths.
- `fun acpi_find_table(signature: u32, index: u32): *sdt_header` — if ACPI v2+ (`revision >= 2`), walk the XSDT (8-byte entries); otherwise walk the RSDT (4-byte entries), scanning for the requested `signature`. `signature` is a 4-char little-endian constant (e.g. `0x43495041` = "APIC"). Returns 0 if not found.
- `fun acpi_get_fadt(): *sdt_header` — find "FADT".
- `fun acpi_get_madt(): *sdt_header` — find "APIC" (the MADT: local APIC + IO-APIC addresses, needed for SMP).

---

## 4. `arch/` — CPU Architectures

### arch/x86_64

> `use "arch/x86_64";`

Architecture-specific x86-64 instructions not covered by `std/cpu`.

- `fun halt(): void` / `fun cli(): void` / `fun sti(): void` / `fun nop(): void` — common ones (duplicated here so `arch/x86_64` is self-contained).

**CPUID** (returns the named register after executing `cpuid`):

- `fun cpuid(eax_in: u32, ecx_in: u32): u32` — returns `EAX`.
- `fun cpuid_ebx(eax_in: u32, ecx_in: u32): u32` — returns `EBX`.
- `fun cpuid_ecx(eax_in: u32, ecx_in: u32): u32` — returns `ECX`.
- `fun cpuid_edx(eax_in: u32, ecx_in: u32): u32` — returns `EDX`.

Example: `cpuid(0, 0)` → highest leaf; `cpuid_ebx(0, 0)` → first 4 bytes of the vendor string "GenuineIntel"/"AuthenticAMD".

**Time-Stamp Counter:**

- `fun rdtsc(): u64` — combines `EDX:EAX` into a 64-bit cycle counter.

### arch/arm64

> `use "arch/arm64";`

⚠️ **Placeholder.** Only `fun halt(): void` exists (executes `wfi`). Real ARM64 support needs entirely different assembly and is not started.

### arch/riscv

> `use "arch/riscv";`

⚠️ **Placeholder.** Same state as arm64 — `halt()` emits `wfi`, nothing else.

---

## 5. `dev/` — Device Drivers and Model

### dev/uart — 16550 UART

> `use "dev/uart";`

A standalone 16550 UART driver (the `std/io` COM functions are the same protocol, but this one has no dependency on `std/io`).

- `fun outb(port: u16, val: u8): void` / `fun inb(port: u16): u8` — port I/O helpers.
- `fun uart_init(port: u16): void` — same 7-step init sequence as `std_io_com_init`.
- `fun uart_putc(port: u16, c: u8): void` — wait for LSR bit 5, then transmit.
- `fun uart_puts(port: u16, s: *u8): void` — transmit a NUL-terminated string.
- `fun uart_getc(port: u16): u8` — wait for LSR bit 0, then read.

Consider `std/io` the canonical version; `dev/uart` exists so a device-driver layer can use UARTs without pulling in the whole `std` stack.

### dev/framework — Bus/device/driver model

> `use "dev/framework";` *(depends on `std/mem`)*

The skeleton of a device model: buses, devices, and enable/disable state.

Structs:

- `device { name:*u8, bus:u32, vendor_id:u32, device_id:u32, irq:u32, mmio_base:u64, mmio_len:u64, io_base:u16, io_len:u16, enabled:u32 }`
- `bus { name:*u8, device_count:u32, devices:**device }`

Global state:

- `set system_buses: [bus; 4]` — up to 4 buses.
- `set bus_count: u32`

Functions:

- `fun framework_init(): void` — reset `bus_count` to 0.
- `fun bus_register(name: *u8): *bus` — claim the next slot in `system_buses` (0 if full).
- `fun bus_add_device(b: *bus, dev: *device): int` — append to the bus's device array (grows by re-allocating from `std_mem_kalloc`; returns −1 if `device_count >= 64`).
- `fun device_init(dev: *device, name: *u8, vendor_id: u32, device_id: u32): void` — zero the IRQ/MMIO/IO fields, set identity.
- `fun device_enable(dev: *device): void` / `fun device_disable(dev: *device): void` — flip `enabled`.
- `fun device_is_enabled(dev: *device): int` — 1 if enabled.

⚠️ No driver registry or probe/attach mechanism yet — just the data model.

---

## 6. `ds/` — Data Structures

### ds/list — Singly linked list

> `use "ds/list";` *(depends on `std/mem`)*

A classic singly linked list storing opaque `*u8` payloads.

Struct: `list_node { data: *u8, next: *list_node }`

- `fun list_create(): *list_node` — an empty list is a null head.
- `fun list_push(head: **list_node, data: *u8): void` — allocate a node from the bump heap and prepend `data`. `head` is a `**` so the caller's head pointer updates.
- `fun list_pop(head: **list_node): *u8` — remove and return the head node's data (0 if empty).
- `fun list_remove(head: **list_node, data: *u8): void` — unlink the first node whose `data` matches (handles head removal).
- `fun list_find(head: *list_node, data: *u8): *list_node` — find the node holding `data` (0 if absent).

⚠️ Nodes are allocated from the bump heap and never freed by `list_pop`.

### ds/ringbuf — Ring buffer

> `use "ds/ringbuf";` *(depends on `std/mem`)*

A byte ring buffer (FIFO) with an explicit `count`, so head/tail don't need to disambiguate empty vs full.

Struct: `ringbuf { buf:*u8, head:u32, tail:u32, size:u32, count:u32 }`

- `fun ringbuf_create(size: u32): *ringbuf` — allocate the struct and `size` bytes of storage.
- `fun ringbuf_push(rb: *ringbuf, byte: u8): int` — append a byte; returns 0, or −1 if full.
- `fun ringbuf_pop(rb: *ringbuf): int` — remove and return a byte (as `int`), or −1 if empty.
- `fun ringbuf_is_empty(rb: *ringbuf): int` — 1 if `count == 0`.
- `fun ringbuf_is_full(rb: *ringbuf): int` — 1 if `count == size`.

Good fit for a keyboard/scancode queue or serial RX buffering behind an IRQ handler.

### ds/bitmap — Bitmap

> `use "ds/bitmap";` *(depends on `std/mem`)*

A bit array for flags/allocators (e.g., frame allocation).

Struct: `bitmap { data:*u8, size:usize }` — `size` is the number of **bits**.

- `fun bitmap_create(size: usize): *bitmap` — allocate the struct and `(size + 7) / 8` bytes.
- `fun bitmap_set(bm: *bitmap, idx: usize): void` — set bit `idx`.
- `fun bitmap_clear(bm: *bitmap, idx: usize): void` — clear bit `idx`.
- `fun bitmap_test(bm: *bitmap, idx: usize): int` — 1 if set.
- `fun bitmap_find_first(bm: *bitmap): usize` — index of the first **clear** bit, or `bm.size` if none.

### ds/hashmap — Hash map

> `use "ds/hashmap";` *(depends on `std/mem`)*

A string-keyed hash map with djb2 hashing and chained buckets (head insertion).

Structs:

- `hashmap_entry { key:*u8, val:*u8, next:*hashmap_entry }`
- `hashmap { buckets:*hashmap_entry, size:u32 }`

- `fun hashmap_hash(key: *u8): u32` — djb2: `hash = hash * 33 + c`, seeded with `5381`.
- `fun hashmap_create(): *hashmap` — 256 buckets, all zeroed via `kalloc`.
- `fun hashmap_put(map: *hashmap, key: *u8, val: *u8): void` — insert or overwrite; chains on collision.
- `fun hashmap_get(map: *hashmap, key: *u8): *u8` — look up; returns 0 if absent.
- `fun hashmap_remove(map: *hashmap, key: *u8): void` — unlink the first matching entry.

⚠️ Keys compare by **pointer identity** (`cur.key == key`), not by string content — duplicate string constants in different globals will not match. Entries aren't freed on remove.

---

## 7. `fs/` — Filesystems

### fs/vfs — Virtual filesystem

> `use "fs/vfs";` *(depends on `std/mem`, `ds/list`)*

A VFS layer: inodes, files, and mount points. No real on-disk filesystem yet.

Structs:

- `inode { ino:u32, mode:u32, size:u64, data:*u8 }` — `data` is a raw byte buffer (for now).
- `file { inode_ptr:*inode, offset:u64, flags:u32 }` — an open file view (position).
- `mount { source:*u8, target:*u8, fs_type:*u8, root:*inode }`

Global state:

- `set mounts: [mount; 8]`
- `set mount_count: u32`

**Mounts:**

- `fun vfs_mount(source, target, fs_type, root): int` — add a mount (up to 8; −1 if full).
- `fun vfs_unmount(source: *u8): int` — remove by source, shifting the array down.
- `fun vfs_get_root(target: *u8): *inode` — the root inode of the mount whose `target` matches.
- `fun vfs_mount_count(): u32` — number of active mounts.

**Files:**

- `fun file_open(node: *inode, flags: u32): *file` — new file at offset 0.
- `fun file_close(f: *file): void` — `std_mem_kfree` the struct.
- `fun file_read(f: *file, buf: *u8, count: u64): u64` — copy bytes from the inode at the current offset (clamped to the remaining size); advances the offset; returns bytes read.
- `fun file_write(f: *file, buf: *u8, count: u64): u64` — copy bytes into the inode at the offset; grows `node.size` if needed; returns bytes written.

⚠️ No directory abstraction, no caching, no actual disk driver. `std_mem_kfree` is a no-op, so `file_close` doesn't reclaim memory.

---

## 8. `net/` — Networking

### net/core — Addressing, endianness, checksums

> `use "net/core";` *(depends on `std/mem`)*

Basic networking primitives, independent of any NIC driver.

Structs:

- `ipv4_addr { bytes:[u8; 4] }`
- `ipv6_addr { bytes:[u8; 16] }`
- `mac_addr { bytes:[u8; 6] }`

**Byte order:**

- `fun net_htons(v: u16): u16` / `fun net_ntohs(v: u16): u16` — host↔network 16-bit (identical, i.e. plain byte swap).
- `fun net_htonl(v: u32): u32` / `fun net_ntohl(v: u32): u32` — host↔network 32-bit byte swap.

**Checksums:**

- `fun net_csum16(data: *u8, len: u32): u16` — the Internet checksum: sum 16-bit big-endian words, fold carries, return the one's-complement. Used for IPv4/ICMP/TCP/UDP.

**Parsing:**

- `fun net_ip4_parse(dst: *ipv4_addr, str: *u8): int` — parse a dotted-quad string into `dst.bytes`. Returns 1 if exactly 4 octets were read, else 0. ⚠️ No bounds check on the address's trailing digits beyond `value` overflowing a `u32`.

---

## 9. `kern/` — Kernel Core

### kern/init — Kernel init and info

> `use "kern/init";` *(depends on `std/debug`, `std/mem`, `std/smp`, `std/acpi`, `std/task`, `dev/framework`, `fs/vfs`)*

Global kernel state and the init plumbing.

Global state:

- `set kern_magic: u32 = 0x1BADB002`
- `set kern_serial_port: u16 = 0x3F8`
- `set g_kernel_lock: std_smp_spinlock`

Struct: `kernel_info { magic:u32, boot_magic:u32, mb_info:u32, cpu_count:u32, memory_kb:u64, uptime_ms:u64 }`

Functions:

- `fun kern_init(boot_magic: u32, mb_info: u32): void` — fill `g_kernel` (magic, boot magic, info pointer, cpu_count=1, memory_kb=0, uptime_ms=0), then call `spin_init`, `framework_init`, `sched_init`.
- `fun kern_get_magic(): u32`
- `fun kern_uptime(): u64`
- `fun kern_tick(delta_ms: u64): void` — accumulate uptime (called from a future timer IRQ).

⚠️ `cpu_count` is hard-coded to 1 and `memory_kb` to 0 — both need the multiboot2 memory map / MADT to be filled in.

### kern/version — Version strings

> `use "kern/version";`

Global version numbers and an optional release name.

- `set kern_version_major: u32 = 0`
- `set kern_version_minor: u32 = 1`
- `set kern_version_patch: u32 = 0`
- `set kern_version_string: *u8`

Functions:

- `fun kern_version_get_major(): u32`
- `fun kern_version_get_minor(): u32`
- `fun kern_version_get_patch(): u32`
- `fun kern_version_set(v: *u8): void` — store a release name pointer.
- `fun kern_version_get_name(): *u8`

---

## 10. Status Legend

| Symbol | Meaning |
|--------|---------|
| ✅ | Fully implemented and exercised (built + used by a running path) |
| ⚠️ | Implemented but stubbed, incomplete, or not yet wired into a running path |

Libraries are verified to compile as freestanding objects in CI-style one-off checks (see `docs/KERNEL.md` §11); the ⚠️ markers above refer to **runtime** completeness, not compile-time validity.
