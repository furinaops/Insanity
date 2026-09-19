# Insanity Kernel — Development Status

A kernel written entirely in the Insanity programming language, targeting x86-64. This document records everything that has been developed so far, what is planned for the future, and what is still left to do.

---

## Table of Contents

1. [Overview](#1-overview)
2. [Building the Kernel](#2-building-the-kernel)
3. [Boot Architecture](#3-boot-architecture)
4. [Verified Boot Paths](#4-verified-boot-paths)
5. [Compiler Features Added for the Kernel](#5-compiler-features-added-for-the-kernel)
6. [Current Kernel Functionality](#6-current-kernel-functionality)
7. [Libraries and Their Kernel Roles](#7-libraries-and-their-kernel-roles)
8. [Development Log (Done)](#8-development-log-done)
9. [Planned for the Future](#9-planned-for-the-future)
10. [What Is Left / Known Gaps](#10-what-is-left--known-gaps)
11. [Verification and Regression](#11-verification-and-regression)

---

## 1. Overview

The Insanity kernel is a small, freestanding x86-64 kernel whose only entry point is written in Insanity. Because no libc exists below it, the kernel relies on:

- **Compiler freestanding mode** (`--freestanding`) — no libc linkage, no runtime.
- **Inline assembly** (`asm` / `asm volatile`) — for privileged CPU instructions (port I/O, `lgdt`, `lidt`, `cli`, `hlt`, CPUID, MSRs, …).
- **A hand-written 32-bit assembly bootstrap** — because every bootloader (GRUB *and* QEMU's PVH loader) enters an x86 kernel in **32-bit protected mode**, while the Insanity compiler emits 64-bit code.

The kernel is an ELF64 binary. Its loadable segments start at physical address `1 MiB`.

### Repository layout

```
Insanity/
├── kernel/
│   ├── boot32.S            # 32-bit → 64-bit assembly bootstrap (ELF entry point)
│   ├── kernel.insanity     # Multiboot2 header + _start + kernel_main (in Insanity)
│   ├── kernel.ld           # Custom linker script (PHDRS, .note.Xen, section layout)
│   └── kernel.elf          # Built kernel image (gitignored build artifact)
├── lib/                    # Insanity kernel libraries (see docs/LIBS.md)
├── tests/                  # Compiler regression tests (freestanding builds)
└── compiler/               # The Rust compiler
```

---

## 2. Building the Kernel

### Prerequisites

| Tool | Purpose |
|------|---------|
| Rust toolchain (nightly, edition 2024) | Compiler source |
| LLVM 22.x | Compiler backend (via inkwell) |
| GNU `as` / GNU `ld` | Assemble bootstrap, link kernel |
| QEMU (`qemu-system-x86_64`) | Emulation + boot verification |
| GRUB + xorriso (`grub-mkrescue`) | Multiboot2 ISO boot test |
| `grub-file` | Validate multiboot headers |

### Build commands

```bash
cd Insanity

# 1. Assemble the 32-bit bootstrap
as -o /tmp/boot32.o kernel/boot32.S

# 2. Compile kernel.insanity in freestanding mode, link with the bootstrap
#    and the custom linker script.
cargo run -q --manifest-path compiler/Cargo.toml -- \
  --f kernel/kernel.insanity \
  --freestanding \
  --linker kernel/kernel.ld \
  --obj /tmp/boot32.o \
  --b kernel/kernel.elf
```

Notes:

- `--obj <file>` may be repeated; extra objects are placed on the `ld` command line *before* the compiler's generated `.o`, so they can satisfy symbols referenced by the Insanity code.
- `--opt <0-3>` may be added to the same command (e.g. `--opt 2`). The kernel builds and boots identically optimized; unoptimized is the default to keep generated code fully predictable when poking MMIO.
- The linker script must define `ENTRY(_bootstrap32)` (the assembly bootstrap). The compiler still requires the Insanity source to define `fun _start(): void` — the 64-bit entry the bootstrap far-jumps to.
- The compiler emits the object to `<output>.o` and deletes it after a successful link.
- The pre-built `./insane` binary at the repo root predates the kernel flags (`--freestanding`, `--linker`, `--obj`); rebuild it with `cargo build --release -p` (or use `cargo run`) for kernel builds.

---

## 3. Boot Architecture

### 3.1 The problem

Two facts drive the design:

1. **GRUB** (multiboot2) enters any kernel in **32-bit protected mode** with `EAX = 0x36D76289` (magic) and `EBX = multiboot-info pointer`.
2. **QEMU's PVH loader** (used by `qemu ... -kernel`) also enters via `jmp *%ecx` in **32-bit protected mode**, with `EBX = &hvm_start_info` and `EAX` unspecified.

Meanwhile Insanity emits 64-bit code. So the ELF entry point cannot be the Insanity `_start` directly — it must be a small 32-bit assembly shim that puts the CPU into long mode, then jumps to `_start`.

### 3.2 `boot32.S` — the 32-bit → 64-bit bootstrap

Entry symbol `_bootstrap32`. It:

1. Sets up an early stack (16 KiB in `.bss`, top ≈ `0x108000`).
2. **Saves the boot registers** — pushes `EAX` (magic) and `EBX` (boot-info pointer) on the stack, because the next steps clobber `EAX`. (This was a real bug: originally the magic check failed under GRUB because `EAX` had been destroyed before `_start` read it.)
3. Builds **identity-mapped 2 MiB pages** for the first 1 GiB:
   - `pml4[0]` (at `0x101000`) → `pdpt`
   - `pdpt[0]` (at `0x102000`) → `pd`
   - `pd` (at `0x103000`): 512 entries of `addr | 0x83` (present, r/w, 2 MiB page)
4. Enables the long-mode preconditions in order: `CR3 = pml4`, `CR4.PAE`, `EFER.LME` (`MSR 0xC0000080`), then `CR0.PG`.
5. Loads a minimal 64-bit GDT (`gdt_desc` at ≈ `0x1000b8`) with selectors `0x08` (code, L-bit) and `0x10` (data), and reloads `SS/DS/ES/FS/GS`.
6. **Restores** `EBX` then `EAX` from the stack (preserving magic + info pointer).
7. **Far-jumps** `ljmp $0x08, $_start` into 64-bit Insanity code.

### 3.3 `kernel.ld` — the linker script

```
ENTRY(_bootstrap32)

PHDRS {
    text   PT_LOAD FLAGS(5);   # R+X
    rodata PT_LOAD FLAGS(4);   # R
    data   PT_LOAD FLAGS(6);   # R+W
    note   PT_NOTE;
}

SECTIONS {
    . = 1M;

    .multiboot : { KEEP(*(.multiboot)) } :text
    .note.Xen  : { <PVH note bytes> }    :note
    .text      : { KEEP(*(.text.boot32)) *(.text) *(.text.*) } :text
    .rodata    : { *(.rodata) *(.rodata.*) } :rodata
    .data      : { *(.data) *(.data.*) } :data
    .bss       : { *(COMMON) *(.bss) *(.bss.*) } :data
    kernel_end = ALIGN(4096);
}
```

Key points:

- **`.multiboot`** is emitted first so the multiboot2 header sits at the very start of the image (required: bootloaders scan the first bytes).
- **`.text.boot32`** (`KEEP(...)`, placed first in `.text`) guarantees the bootstrap lands right after the header at a low, fixed offset (entry ≈ `0x100030`).
- **`.note.Xen`** is emitted into a dedicated `PT_NOTE` program header. This is the **Xen PVH** note that QEMU's `-kernel` loader searches for. Its content is built by hand:
  ```
  namesz = 4, descsz = 8, type = 18   (XEN_ELFNOTE_PHYS32_ENTRY)
  name   = "Xen\0"
  value  = _bootstrap32                (8-byte physical entry address)
  ```
  Because `type = 18` is emitted with an 8-byte payload, the `p_align` handling in QEMU's loader lines up the descriptor and the entry address is read correctly.
- `kernel_end` marks the end of the image (usable by a future physical memory manager).

### 3.4 `kernel.insanity`

Two parts:

1. **Multiboot2 header** — a set of `set` globals placed in `.multiboot` via the `#[section(".multiboot")]` attribute:
   ```
   magic     = 0xE85250D6
   arch      = 0        (x86, 32-bit)
   len       = 24       (header length)
   checksum  = 0x17ADAF12   (magic+arch+len+checksum ≡ 0 mod 2^32)
   end tag   = type 0, flags 0, size 8
   ```
   Validated with `grub-file --is-x86-multiboot2 kernel/kernel.elf`.

2. **`_start()`** — the 64-bit entry:
   ```insanity
   fun _start(): void {
       set magic: u32 = 0;
       set mb_info: u32 = 0;
       asm volatile("mov %eax, %0" : "={eax}" (magic));
       asm volatile("mov %ebx, %0" : "={ebx}" (mb_info));
       kernel_main(magic, mb_info);
       loop { arch_x86_64_halt(); }
   }
   ```
   `EAX`/`EBX` are captured *first*, before any compiler-generated code can clobber them.

3. **`kernel_main()`** — the real init sequence (see §6).

---

## 4. Verified Boot Paths

### 4.1 QEMU PVH (`-kernel`)

```bash
qemu-system-x86_64 -kernel kernel/kernel.elf \
  -display none -serial stdio \
  -device isa-debug-exit,iobase=0xf4 -m 64M
```

Expected output and clean exit:

```
Insanity kernel booting
kernel initialized
mb_info=1580
```

QEMU exits with status `1` (this is the *clean* result of `std_debug_qemu_exit(0)` via the isa-debug-exit device; `-no-shutdown` must **not** be passed or the exit is suppressed).

### 4.2 GRUB multiboot2 (ISO)

```bash
mkdir -p /tmp/isodir/boot/grub
cp kernel/kernel.elf /tmp/isodir/boot/kernel.elf

cat > /tmp/isodir/boot/grub/grub.cfg <<'EOF'
set timeout=0
menuentry "insanity" {
  multiboot2 /boot/kernel.elf
  boot
}
EOF

grub-mkrescue -o /tmp/insanity.iso /tmp/isodir

qemu-system-x86_64 -cdrom /tmp/insanity.iso -boot d \
  -display none -serial stdio \
  -device isa-debug-exit,iobase=0xf4 -m 64M
```

Expected output and clean exit:

```
Insanity kernel booting
kernel initialized
mb_info=109790
```

`mb_info` is the multiboot2 info structure address (PVH passes a *start_info* instead, hence the different value). Both paths boot the *same* kernel image with the *same* code.

### 4.3 What was learned (and fixed) along the way

| Problem | Resolution |
|---------|-----------|
| QEMU 11 multiboot loader rejects 64-bit ELF (`-kernel`) | Use the PVH path: add `.note.Xen` note + 32-bit entry |
| Multiboot2 header checksum invalid (`0x17ADAF12` is the correct one) | Verified with `grub-file --is-x86-multiboot2` |
| GRUB boots the kernel in 32-bit protected mode | Wrote `boot32.S` bootstrap; `_bootstrap32` is the ELF entry |
| Bootstrap clobbered `EAX` (magic) before `_start` | Save/restore `EAX`/`EBX` on the early stack (§3.2) |
| Serial output showed literal `\n` | Added string-escape processing to the lexer |
| `-no-shutdown` swallowed the `qemu_exit` | Omit it; clean exit is reported as status 1 |
| Stale ISO gave a misleading GRUB failure | Always rebuild the ISO from the current `kernel.elf` |

---

## 5. Compiler Features Added for the Kernel

All of these were required before the kernel could boot:

1. **`--freestanding`** — no libc; link with `ld` instead of `cc -lc`. Requires an `_start` symbol; no `main` needed.
2. **`--linker <file>`** — custom linker script (`ld -T`).
3. **`--obj <file>`** (repeatable) — extra object files on the `ld` command line before the generated object (used for `boot32.o`).
4. **`#[section("...")]` attribute** — place globals in a named section (used for the multiboot2 header).
5. **`asm` / `asm volatile` inline assembly** with GCC-style constraints (`"={eax}"`, `"{dx}"`, …).
6. **String escape processing** in the lexer: `\n`, `\r`, `\t`, `\0`, `\\`, `\"`, `\xNN`.
7. **Field-of-array codegen fix** — `arr[i].field` compiled to `i32 0` in pointer contexts; now emits a real GEP chain.
8. **Structs, pointers, pointer arithmetic, casts, arrays, `sizeof`** — already present; exercised heavily by the kernel libraries.

---

## 6. Current Kernel Functionality

At boot, `kernel_main()`:

1. Validates the boot magic:
   - accepts multiboot2 magic `0x36D76289`, **or**
   - accepts a boot-info structure whose first `u32` is the PVH `hvm_start_info` magic `0x336EC578`.
   - otherwise panics (`std_debug_panic` → `cli; hlt` loop).
2. Initializes the COM1 serial port (`0x3F8`) and prints `"Insanity kernel booting\n"`.
3. Initializes the GDT (`std_gdt_gdt_init`) and IDT (`std_intr_idt_init`) in long mode.
4. Reads a CPUID brand leaf (`arch_x86_64_cpuid_ebx`).
5. Prints `"kernel initialized"`, then `mb_info=<hex>` using the Insanity `fmt.utoa` converter.
6. Exits QEMU cleanly via `std_debug_qemu_exit(0)` (writes to isa-debug-exit port `0xF4`).
7. Halts forever in the idle loop.

Everything after `qemu_exit` (the loop, IDT/GDT contents) is scaffolding for the next milestones.

---

## 7. Libraries and Their Kernel Roles

The kernel uses the libraries under `lib/`. Each is documented in depth in [LIBS.md](./LIBS.md).

| Library | Role in the kernel |
|---------|--------------------|
| `std/io` | COM serial output, port I/O, MMIO helpers (used at boot) |
| `std/gdt` | GDT setup for 64-bit long mode |
| `std/intr` | IDT setup, `cli`/`sti` |
| `std/debug` | Panic loop, QEMU exit, Bochs breakpoint |
| `std/fmt` | `utoa`/`itoa` for printing numbers |
| `std/types` | Unit constants (`KIB`…`GIB`), alignment helpers |
| `arch/x86_64` | CPUID, `rdtsc`, halt/cli/sti/nop |
| `std/cpu` | CR0–CR4, MSRs, `invlpg`, TLB flush, interrupt flag save/restore |
| `std/mem` | `memcpy/memset/memcmp/memmove`, bump allocator (`kalloc`/`kfree`) |
| `std/smp` | Spinlocks, IRQ-save locking, atomics (for future MP boot) |
| `std/time` | PIT 8254 counter/init |
| `std/syscall` | `syscall` instruction ABI (for future user mode) |
| `std/task` | Cooperative task queue (needs context switching) |
| `std/elf` | ELF64 loader (for future module/process loading) |
| `std/acpi` | RSDP/XSDT/RDT discovery (MADT/FADT) |
| `std/pci` | PCI config space via `0xCF8/0xCFC` |
| `dev/framework` | Bus/device/driver model |
| `dev/uart` | 16550 UART driver |
| `fs/vfs` | Inode/file/mount VFS abstractions |
| `net/core` | Addressing + endianness + checksums |
| `ds/*` | List, ring buffer, bitmap, hash map |
| `kern/*` | Kernel info/version globals, init plumbing |

---

## 8. Development Log (Done)

Chronological summary of completed work:

1. **Freestanding pipeline** — `--freestanding` links with `ld`, no libc. Kernel source must define `_start`.
2. **Header development** — wrote a multiboot header in `.insanity` via `#[section(".multiboot")]`.
3. **Checksum debugging** — multiboot checksums must satisfy `sum ≡ 0 (mod 2^32)`; verified both multiboot2 and (formerly) multiboot1 with `grub-file`.
4. **QEMU 11 / PVH investigation** — traced QEMU source (`hw/i386/x86-common.c`, `hw/i386/multiboot.c`, `pc-bios/optionrom/pvh*.S`): QEMU rejects ELF64 for `-kernel`, and PVH enters in 32-bit mode.
5. **`boot32.S` bootstrap** — identity paging, PAE, EFER.LME, 64-bit GDT, far jump.
6. **`--obj` flag** — allow extra objects (the bootstrap) at link time.
7. **PVH note in linker script** — `.note.Xen` with `XEN_ELFNOTE_PHYS32_ENTRY` (type 18) pointing at `_bootstrap32`.
8. **First PVH boot** — serial output working; fixed literal-`\n` with lexer escape support.
9. **Clean QEMU exit** — `isa-debug-exit` device; removed `-no-shutdown`; `EXIT=1` is the expected success signal.
10. **GRUB multiboot2 boot** — fixed the clobbered-`EAX` bug in the bootstrap; verified with a fresh GRUB ISO. Both boot paths now print identical kernel messages.
11. **Regression suite** — all core tests plus every library build as freestanding objects (see §11).

---

## 9. Planned for the Future

Priority-ordered roadmap for the kernel (details in `docs/v2_PLAN.md`):

1. **Physical memory management (PMM)** — use `kernel_end` + multiboot2 memory map (`mb_info`) to build a proper frame allocator (replaces the static 64 KiB bump heap).
2. **Virtual memory (VMM)** — own page tables (not the identity map from `boot32.S`), `mmap/unmap`, TLB management, high-half mapping.
3. **Interrupts** — wire real IDT entries (currently the IDT is loaded but unpopulated): IRQ0 (PIT), keyboard, exceptions with error codes and a CPU-state dump.
4. **PIC/APIC** — remap the 8259 PIC; then move to the local APIC/IO-APIC.
5. **Timers** — PIT → LAPIC timer; `kern_tick` already exists to accumulate uptime.
6. **Context switching / scheduler** — turn the current cooperative round-robin (`std/task`) into a preemptive scheduler with stack-based `context_switch`, TSS IST, and `sysret`/`swapgs`.
7. **User mode + syscalls** — use `std/syscall` ABI; first ring-3 process.
8. **Heap** — real `kalloc/kfree` (free-list allocator) replacing the bump allocator.
9. **Drivers** — UART/VGA keyboard, framebuffer (`std/fb`), PCI enumeration (`std/pci`), NIC.
10. **SMP** — parse MADT, send INIT-SIPI, boot APs using `std/smp` spinlocks/atomics.
11. **Filesystem** — VFS with an actual filesystem (tarfs for initramfs first).
12. **Networking** — Ethernet driver + IPv4/IPv6 helpers from `net/core`.

---

## 10. What Is Left / Known Gaps

Not planned-in-detail yet, or explicitly stubbed:

- **Panic output** — `std_debug_panic` currently `cli; hlt`s without printing the message. Needs a serial fallback + register/stack dump.
- **`kfree` is a no-op** — freed memory is not reclaimed; the bump allocator never returns pages.
- **`pci_scan()` is empty** — config-space read/write exist; enumeration does not.
- **IDT entries are not wired** — `idt_init` loads a descriptor with all-zero entries; exceptions/IRQs will triple-fault.
- **`gdt_init`/`tss_load`** — the TSS descriptor is not actually populated; IST switching is unused.
- **`sched_yield`** — round-robin queue exists but there is **no context switch**: tasks never actually switch stacks.
- **`syscall_enter`** — the ABI helpers compile; there is no `MSR_STAR`/`MSR_LSTAR` setup and no user mode.
- **`acpi_checksum`** — implemented but not yet used to validate tables before use.
- **`memmove` overlap** — the backward copy path exists but is untested.
- **`hexdump`** — `std_fmt_hexdump` walks the buffer but does not print anything yet.
- **`arch/arm64` and `arch/riscv`** — placeholder only (`wfi`); no real asm.
- **Multiboot1 boot** — QEMU's multiboot1 loader cannot load this ELF64; if BIOS/GRUB legacy multiboot1 support is ever needed, a separate 32-bit multiboot1 header/entry would be required.
- **No Makefile/build script** — kernel build is a documented two-command sequence, not yet automated.
- **Root `./insane` binary is stale** — predates `--freestanding`/`--linker`/`--obj`; rebuild before kernel builds.

---

## 11. Verification and Regression

The compiler is exercised freestanding with the following tests (all must say `built: a.out (freestanding)`):

```bash
for t in test_all test_struct test_all_features test_kernel_struct; do
  cargo run -q --manifest-path compiler/Cargo.toml -- --f tests/$t.insanity --freestanding
done
```

Every library is compiled as a freestanding object using an isolated `use "<path>"; fun _start(): void {}` program — this validates that each library's declarations type-check and link:

```bash
for lib in std/acpi std/elf std/syscall std/smp std/task net/core dev/framework \
           fs/vfs kern/init kern/version std/mem std/gdt std/intr std/time \
           std/pci std/debug arch/x86_64 dev/uart std/fb ds/ringbuf ds/list \
           ds/bitmap ds/hashmap; do
  printf 'use "%s";\nfun _start(): void {\n}\n' "$lib" > /tmp/lb.insanity
  cargo run -q --manifest-path compiler/Cargo.toml -- --f /tmp/lb.insanity --freestanding
done
```

Boot verification:

```bash
grub-file --is-x86-multiboot2 kernel/kernel.elf   # must exit 0
readelf -l kernel/kernel.elf                       # expect 3 LOAD + 1 NOTE segment
# then the two QEMU runs from §4.
```

Current status: **all tests green, both boot paths verified** (PVH and GRUB multiboot2).
