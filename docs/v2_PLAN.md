# Insanity v2 — Kernel Development Roadmap

**From application compiler to systems-language kernel toolchain.**

This document lays out everything Insanity needs to become a viable language for writing operating system kernels, bootloaders, and embedded systems — competing with C at the systems level while maintaining minimal syntax.

---

## Table of Contents

1. [Philosophy Shift](#1-philosophy-shift)
2. [Phase 0 — Freestanding Environment](#2-phase-0--freestanding-environment)
3. [Phase 1 — Core Language Features for Systems](#3-phase-1--core-language-features-for-systems)
4. [Phase 2 — Kernel Standard Library (stdlib)](#4-phase-2--kernel-standard-library-stdlib)
5. [Phase 3 — Hardware Abstraction Libraries](#5-phase-3--hardware-abstraction-libraries)
6. [Phase 4 — Kernel Services](#6-phase-4--kernel-services)
7. [Phase 5 — Bootable Target](#7-phase-5--bootable-target)
8. [Complete Library Reference](#8-complete-library-reference)
9. [Example: Minimal Kernel](#9-example-minimal-kernel)
10. [Toolchain Requirements](#10-toolchain-requirements)

---

## 1. Philosophy Shift

The current Insanity (v1) is an application-level language: it assumes a host OS, libc, `main()` returning to the shell, and `printf`/`malloc` from glibc.

**v2 must become freestanding.** A kernel has no OS beneath it — Insanity must provide everything:

| v1 (app) | v2 (kernel) |
|----------|------------|
| `ini main()` → `i32 @main()` | `ini _start()` → entry point, no return |
| Links with `-lc` (glibc) | Links `-nostdlib -ffreestanding -lgcc` |
| Uses `printf` from libc | Uses `io_putchar` written in Insanity |
| Uses `malloc`/`free` from libc | Uses `mem_pmm_alloc` / `mem_vmm_map` |
| Runtime provided by OS | No runtime — bare metal from byte 0 |
| Automatic `.rodata` strings | Manual section control |
| Single function | Unlimited functions, calling convention |
| No inline assembly | `asm` intrinsic for CPU instructions |
| No pointer arithmetic | Full pointer model (`*T`, `&`, `[]`) |
| No volatile | `volatile` keyword for MMIO |
| No attributes | `#[attribute]` for section, aligned, packed, interrupt |
| PIE linked | Linker script controlled, fixed addresses |

---

## 2. Phase 0 — Freestanding Environment

### Goal
Compile Insanity to a standalone binary with no libc, no CRT, no OS dependencies.

### Language Additions

#### 2a. User-Defined Functions

```ini
fun add(a: int, b: int): int {
    return a + b;
}
```

- `fun` keyword for function definitions
- Multiple functions allowed (not just `ini main`)
- Parameters and return values
- Calling convention: System V AMD64 (default), `#[interrupt]` for ISRs
- No function overloading (keep it simple)
- No closures or lambdas

#### 2b. Entry Point Change

```ini
// Kernel entry — _start is the ELF entry point, not main
fun _start(): void {
    // No OS to return to — infinite loop or hlt
    asm("cli; hlt");
}
```

- `ini main()` is no longer required for freestanding targets
- `_start` is the default ELF entry (configurable via linker script)
- Return type `void` means the function never returns
- Compiler does not auto-generate a `ret` instruction for `void` entry points

#### 2c. No-Libc Mode

```bash
insane --f kernel.insanity --b kernel.bin --freestanding --linker kernel.ld
```

- `--freestanding`: No implicit `printf`/`malloc`/`free` declarations
- `--linker <file>`: Custom linker script instead of default
- `--target x86_64-elf`: Cross-compilation support

#### 2d. Compiler Attributes

```ini
#[packed]
struct idt_entry {
    offset_low: u16;
    selector: u16;
    ist: u8;
    flags: u8;
    offset_mid: u16;
    offset_high: u32;
    zero: u32;
}

#[interrupt]
fun isr_handler(): void {
    // Called from IDT — compiler handles iretq vs ret
}

#[section(".multiboot")]
set magic: int = 0x1BADB002;

#[aligned(4096)]
set page_table: u8[4096];
```

Attributes list:

| Attribute | Applies to | Description |
|-----------|-----------|-------------|
| `#[packed]` | Struct | No padding between fields |
| `#[aligned(N)]` | Var, struct | Force alignment to N bytes |
| `#[section("name")]` | Var, function | Place in specific ELF section |
| `#[interrupt]` | Function | Uses `iretq` instead of `ret` |
| `#[naked]` | Function | No prologue/epilogue generated |
| `#[volatile]` | Variable access | All loads/stores are volatile |
| `#[used]` | Variable | Prevent linker from discarding |

---

## 3. Phase 1 — Core Language Features for Systems

### 3a. Types — Unsigned and Fixed-Width

```ini
u8    // unsigned 8-bit
u16   // unsigned 16-bit
u32   // unsigned 32-bit
u64   // unsigned 64-bit
i8    // signed 8-bit
i16   // signed 16-bit
i32   // signed 32-bit (current int)
i64   // signed 64-bit
f32   // 32-bit float
f64   // 64-bit float (current float)
usize // pointer-sized unsigned
bool  // boolean (no change)
char  // 8-bit character
```

### 3b. Pointers

```ini
set ptr: *u8;           // pointer to u8
set ptr: *volatile u32; // volatile pointer to u32
set val: u8 = *ptr;     // dereference (read)
*ptr = 42;              // dereference (write)
```

- `*T` — typed pointer (with address space)
- `*volatile T` — volatile pointer (every access is a load/store, never optimized away)
- `null` — null pointer literal
- Pointer arithmetic: `ptr + 1`, `ptr - 1`, `ptr - ptr2`
- No implicit pointer-to-integer casts (explicit `as` required)

### 3c. Arrays

```ini
// Static array
set buf: [256]u8;           // 256 bytes on stack
set buf: [1024]u8 = zero;   // zero-initialized

// Array access
set x: u8 = buf[0];
buf[42] = 0xFF;

// Multidimensional
set matrix: [16][16]i32;
```

- Bounds checking is NOT performed (kernel — performance critical)
- Arrays decay to pointers when passed to functions
- `zero` keyword for zero-initialization

### 3d. Structs

```ini
#[packed]
struct framebuffer {
    address: *u8;
    width: u32;
    height: u32;
    pitch: u32;
    bpp: u8;
}

// Usage
set fb: framebuffer;
fb.address = 0xFD000000;
set pixel: u8 = fb.address[0];

// Pointer to struct
set fbp: *framebuffer = &fb;
fbp.width = 1024;
```

- Struct fields are accessed with `.`
- `&` operator takes address of variable
- Structs can be passed by value or by pointer to functions
- No inheritance, no methods (keep it simple — kernel doesn't need OOP)

### 3e. Inline Assembly

```ini
// Basic asm
asm("cli");
asm("hlt");

// Asm with operands (AT&T syntax by default)
set cr0: u64;
asm("mov %%cr0, %0" : "=r" (cr0));
asm("mov %0, %%cr0" : : "r" (cr0 | 0x80000001));

// Volatile asm (don't optimize away)
asm volatile("wbinvd");

// Asm with labels and branches
asm volatile(
    "1: nop\n"
    "   loop 1b"
    :
    : "c" (100)
);
```

- `asm("string")` — basic inline assembly
- `asm volatile("string")` — prevent removal/ reordering
- Operand constraints: `"r"`, `"m"`, `"i"`, `"=r"`, `"+r"`, `"rmi"`
- Clobber list: `asm("...": out: in: "memory", "cc")`
- No Intel syntax initially (AT&T default, Intel via attribute later)

### 3f. Type Casts

```ini
// Safe pointer casts
set ptr: *u8 = &buf;
set word_ptr: *u16 = ptr as *u16;

// Integer to pointer
set fb_addr: *framebuffer = 0xFD000000 as *framebuffer;

// Pointer to integer
set addr: usize = ptr as usize;

// Truncation/extention
set x: u32 = 0xDEADBEEF;
set lo: u16 = x as u16;    // 0xBEEF
set hi: u8 = (x >> 16) as u8;  // 0xDE
```

- `as` keyword for explicit type conversion
- No implicit casts (except integer promotion in expressions)
- Pointer-integer casts must be explicit

### 3g. Volatile

```ini
// MMIO register access
set uart: *volatile u8 = 0x3F8 as *volatile u8;

// Every read/write generates a load/store instruction
*uart = 'A';                    // store (never optimized away)
set status: u8 = *uart;        // load
```

- `*volatile T` — volatile pointer type
- Compiler emits a load/store for every access
- No merging, no reordering, no elimination

### 3h. Enum

```ini
enum page_flags {
    PRESENT = 1,
    WRITABLE = 2,
    USER = 4,
    WRITE_THROUGH = 8,
    CACHE_DISABLE = 16,
    ACCESSED = 32,
    DIRTY = 64,
    HUGE = 128,
}

set flags: page_flags = page_flags.PRESENT | page_flags.WRITABLE;
```

- Enum values are compile-time constants
- Strongly typed (no implicit conversion from int)
- Bitwise OR works between same enum type

### 3i. Union

```ini
union descriptor {
    raw: u64;
    struct {
        limit_low: u16;
        base_low: u16;
        base_mid: u8;
        access: u8;
        granularity: u8;
        base_high: u8;
    } fields;
}
```

- All fields share the same memory
- Use with `#[packed]` for hardware descriptors (GDT, IDT)

### 3j. Control Flow — Loop

```ini
while condition {
    // body
}

loop {
    // infinite loop — compiler emits "jmp $"
    if condition {
        break;
    }
}

for set i: int = 0; i < 10; i = i + 1 {
    // counted loop
}
```

- `while` — condition-checked loop
- `loop` — infinite loop (no condition)
- `for` — C-style counted loop
- `break` — exit loop
- `continue` — skip to next iteration

### 3k. Switch/Match

```ini
switch x {
    case 0: {
        print("zero");
    }
    case 1, 2: {
        print("one or two");
    }
    default: {
        print("other");
    }
}
```

- Integer switch with jump table optimization where possible
- Fall-through is explicit with `fallthrough` keyword
- No pattern matching (keep it simple)

### 3l. `use` — Library Import System

```ini
// Import a library
use "io";

// Import with alias
use "mem/pmm" as pmm;

// Import specific symbols
use "io" with { print_string, print_hex };

// Now use the library functions
io.print_string("hello");
pmm.alloc(4096);
```

The `use` statement:
1. Looks for the library in `$INSANITY_LIB/` or `./lib/`
2. Imports all public symbols from the library
3. Qualified access: `namespace.symbol`
4. `as` provides a shorter namespace alias
5. `with` selectively imports names into current scope (unqualified)

Each library is a collection of `.insanity` source files with a public API surface.

---

## 4. Phase 2 — Kernel Standard Library (stdlib)

All libraries follow the convention:

```ini
// lib/<category>/<name>.insanity
// Accessed via: use "<category>/<name>";
```

### 4.1 `use "types"` — Basic Type Utilities

```ini
// Size constants
set KiB: usize = 1024;
set MiB: usize = 1024 * 1024;
set GiB: usize = 1024 * 1024 * 1024;

// NULL constant
set NULL: *void = 0 as *void;

// Offset of a field in a struct (compile-time)
fun offset_of(type: usize, field: usize): usize;
```

### 4.2 `use "io"` — I/O Ports and MMIO

```ini
// Port I/O (x86)
fun inb(port: u16): u8;
fun inw(port: u16): u16;
fun inl(port: u16): u32;
fun outb(port: u16, val: u8): void;
fun outw(port: u16, val: u16): void;
fun outl(port: u16, val: u32): void;

// MMIO helpers
fun mmio_read8(addr: *volatile u8): u8;
fun mmio_write8(addr: *volatile u8, val: u8): void;
fun mmio_read32(addr: *volatile u32): u32;
fun mmio_write32(addr: *volatile u32, val: u32): void;

// Serial/COM port
fun com_init(port: u16): void;
fun com_putchar(port: u16, c: char): void;
fun com_puts(port: u16, s: *char): void;
fun com_getchar(port: u16): char;

// Framebuffer (VESA/LFB)
fun fb_init(): int;
fun fb_putchar(c: char, x: u32, y: u32, color: u32): void;
fun fb_clear(color: u32): void;
fun fb_scroll(): void;

// Console (abstracted output)
fun console_init(): void;
fun console_write(s: *char): void;
fun console_printf(fmt: *char, ...): void;
```

Implementation: wraps `asm` for port I/O, direct `*volatile` stores for MMIO.

### 4.3 `use "mem"` — Memory Management

```ini
// Physical Memory Manager (PMM)
fun pmm_init(mmap: *multiboot_mmap, mmap_len: u32): void;
fun pmm_alloc(pages: usize): *void;    // returns physical address
fun pmm_free(addr: *void, pages: usize): void;
fun pmm_available(): usize;            // free pages count

// Virtual Memory Manager (VMM) — x86_64 paging
fun vmm_init(): void;
fun vmm_map(phys: *void, virt: *void, flags: u64): void;
fun vmm_unmap(virt: *void): void;
fun vmm_lookup(virt: *void): *void;   // returns phys address
fun vmm_switch(cr3: *void): void;     // switch address space

// Heap allocator (kernel heap)
fun kalloc(size: usize): *void;
fun kfree(ptr: *void): void;
fun krealloc(ptr: *void, size: usize): *void;

// Memory operations
fun memcpy(dst: *void, src: *void, n: usize): *void;
fun memset(ptr: *void, val: u8, n: usize): *void;
fun memcmp(a: *void, b: *void, n: usize): int;
fun memmove(dst: *void, src: *void, n: usize): *void;
```

### 4.4 `use "cpu"` — CPU Control

```ini
// CPU identification
fun cpu_vendor(): *char;
fun cpu_features(): u64;        // CPUID feature bitmap
fun cpu_cores(): u32;

// Control registers
fun read_cr0(): u64;
fun write_cr0(val: u64): void;
fun read_cr2(): u64;
fun read_cr3(): u64;
fun write_cr3(val: u64): void;
fun read_cr4(): u64;
fun write_cr4(val: u64): void;

// Model-Specific Registers
fun read_msr(msr: u32): u64;
fun write_msr(msr: u32, val: u64): void;

// CPU state
fun halt(): void;               // hlt
fun pause(): void;              // pause (spinlock hint)
fun cli(): void;                // disable interrupts
fun sti(): void;                // enable interrupts
fun nop(): void;
fun wfi(): void;                // wait for interrupt (ARM)

// TLB management
fun invlpg(addr: *void): void;  // invalidate TLB entry
fun tlb_flush(): void;          // full TLB flush
```

### 4.5 `use "intr"` — Interrupt Handling

```ini
// IDT (x86_64)
fun idt_init(): void;
fun idt_set_entry(vector: u8, handler: *void, selector: u16, flags: u8): void;
fun idt_load(): void;           // lidt

// ISR registration
fun isr_register(vector: u8, handler: *void): void;
fun isr_unregister(vector: u8): void;

// IRQ management (PIC / IOAPIC)
fun pic_remap(offset_master: u8, offset_slave: u8): void;
fun pic_mask(irq: u8): void;
fun pic_unmask(irq: u8): void;
fun pic_send_eoi(irq: u8): void;

// APIC
fun lapic_init(): void;
fun lapic_send_eoi(): void;
fun lapic_read(reg: u32): u32;
fun lapic_write(reg: u32, val: u32): void;
fun ioapic_init(): void;
fun ioapic_redirect(irq: u8, vector: u8, apic_id: u8): void;

// Interrupt flags
fun intr_save(): u64;           // save RFLAGS.IF
fun intr_restore(flags: u64): void;  // restore RFLAGS.IF
fun intr_disable(): void;       // cli + return previous state
fun intr_enable(): void;
```

### 4.6 `use "task"` — Task / Process Management

```ini
// Context switching
struct context {
    r15: u64;
    r14: u64;
    r13: u64;
    r12: u64;
    rbx: u64;
    rbp: u64;
    rip: u64;
    rsp: u64;
}

// Task control block
struct task {
    pid: u32;
    state: u32;          // RUNNING, SLEEPING, ZOMBIE, etc.
    context: context;
    kernel_stack: *u8;
    page_table: *void;   // CR3 value
    next: *task;
}

// Scheduler
fun sched_init(): void;
fun sched_spawn(entry: *void, stack: *u8, flags: u32): *task;
fun sched_yield(): void;
fun sched_exit(code: u32): void;
fun sched_current(): *task;

// Context switch (written in asm)
fun context_switch(old: *context, new: *context): void;

// Spinlocks
struct spinlock {
    locked: u8;
}

fun spin_init(lock: *spinlock): void;
fun spin_acquire(lock: *spinlock): void;
fun spin_release(lock: *spinlock): void;
fun spin_irq_acquire(lock: *spinlock): *u64;  // returns previous flags
fun spin_irq_release(lock: *spinlock, flags: u64): void;

// Mutex
struct mutex {
    lock: spinlock;
    holder: *task;
}

fun mutex_init(m: *mutex): void;
fun mutex_acquire(m: *mutex): void;
fun mutex_release(m: *mutex): void;
```

### 4.7 `use "time"` — Timers and Clocks

```ini
// PIT (Programmable Interval Timer)
fun pit_init(freq: u32): void;
fun pit_sleep(ms: u32): void;       // busy-wait

// HPET (High Precision Event Timer)
fun hpet_init(): void;
fun hpet_nanosleep(ns: u64): void;  // busy-wait

// APIC Timer
fun apic_timer_init(freq: u32): void;
fun apic_timer_read(): u64;
fun apic_timer_usleep(us: u64): void;

// System time
fun time_since_boot(): u64;  // milliseconds
fun time_get_uptime(): *char;

// Scheduler timeouts
fun sched_sleep(ms: u32): void;  // yield until timeout
```

### 4.8 `use "gdt"` — Global Descriptor Table (x86_64)

```ini
struct gdt_entry {
    limit_low: u16;
    base_low: u16;
    base_mid: u8;
    access: u8;
    granularity: u8;
    base_high: u8;
}

struct tss {
    reserved0: u32;
    rsp0: u64;         // kernel stack for ring 0
    rsp1: u64;
    rsp2: u64;
    reserved1: u64;
    ist1: u64;
    ist2: u64;
    ist3: u64;
    ist4: u64;
    ist5: u64;
    ist6: u64;
    ist7: u64;
    reserved2: u64;
    reserved3: u16;
    iopb_offset: u16;
}

fun gdt_init(): void;
fun gdt_set_entry(idx: u32, base: u32, limit: u32, access: u8, gran: u8): void;
fun gdt_load(): void;            // lgdt
fun tss_init(): void;
fun tss_set_kernel_stack(rsp: u64): void;
fun tss_load(): void;            // ltr
```

### 4.9 `use "pci"` — PCI Bus

```ini
struct pci_device {
    bus: u8;
    slot: u8;
    func: u8;
    vendor_id: u16;
    device_id: u16;
    class_code: u32;
    bar0: u64;
    bar1: u64;
    bar2: u64;
    bar3: u64;
    bar4: u64;
    bar5: u64;
}

fun pci_init(): void;
fun pci_read_config(bus: u8, slot: u8, func: u8, offset: u8): u32;
fun pci_write_config(bus: u8, slot: u8, func: u8, offset: u8, val: u32): void;
fun pci_scan(): void;                  // enumerate all devices
fun pci_find(vendor: u16, device: u16): *pci_device;
fun pci_enable_bus_mastering(dev: *pci_device): void;
fun pci_get_bar(dev: *pci_device, bar_idx: u32): u64;
```

### 4.10 `use "acpi"` — ACPI

```ini
struct rsdp {
    signature: [8]char;
    checksum: u8;
    oem_id: [6]char;
    revision: u8;
    rsdt_address: u32;
    xsdt_address: u64;
    ext_checksum: u8;
    reserved: [3]u8;
}

struct mcfg {    // PCIe MMIO config space
    base_address: u64;
    segment_group: u16;
    start_bus: u8;
    end_bus: u8;
    reserved: u32;
}

fun acpi_init(): void;
fun acpi_find_table(signature: *char): *void;  // returns table header
fun acpi_get_rsdp(): *rsdp;
fun acpi_pcie_base(): u64;                     // from MCFG
fun acpi_shutdown(): void;
fun acpi_reboot(): void;
```

### 4.11 `use "fb"` — Framebuffer Graphics

```ini
struct fb_info {
    address: *u8;
    width: u32;
    height: u32;
    pitch: u32;
    bpp: u8;
    red_mask: u8;
    green_mask: u8;
    blue_mask: u8;
}

fun fb_init(info: *fb_info): int;
fun fb_put_pixel(x: u32, y: u32, color: u32): void;
fun fb_fill_rect(x: u32, y: u32, w: u32, h: u32, color: u32): void;
fun fb_draw_char(x: u32, y: u32, c: char, fg: u32, bg: u32): void;
fun fb_draw_string(x: u32, y: u32, s: *char, fg: u32, bg: u32): void;
fun fb_clear(color: u32): void;
fun fb_swap_buffers(): void;  // double buffering
```

### 4.12 `use "fs"` — File Systems

```ini
// Virtual File System (VFS)
struct vfs_node {
    name: *char;
    inode: u64;
    size: u64;
    type: u32;          // FILE = 0, DIR = 1, MOUNT = 2
    read: *fun(self: *vfs_node, offset: u64, size: u64, buf: *u8): u64;
    write: *fun(self: *vfs_node, offset: u64, size: u64, buf: *u8): u64;
    open: *fun(self: *vfs_node, flags: u32): int;
    close: *fun(self: *vfs_node): void;
    next: *vfs_node;
    children: *vfs_node;
}

fun vfs_init(): void;
fun vfs_mount(path: *char, device: *void, fs_type: *char): int;
fun vfs_open(path: *char, flags: u32): *vfs_node;
fun vfs_read(node: *vfs_node, offset: u64, size: u64, buf: *u8): u64;
fun vfs_write(node: *vfs_node, offset: u64, size: u64, buf: *u8): u64;
fun vfs_close(node: *vfs_node): void;
fun vfs_list(path: *char): *vfs_node;  // returns child list

// devfs (device file system)
fun devfs_init(): void;
fun devfs_register(name: *char, read: *fun, write: *fun): void;

// ext2, FAT32, etc. (filesystem drivers)
fun ext2_mount(device: *void): *vfs_node;
fun fat32_mount(device: *void): *vfs_node;
```

### 4.13 `use "elf"` — ELF Loader

```ini
struct elf_header {
    magic: [4]u8;
    bits: u8;           // 1 = 32-bit, 2 = 64-bit
    endian: u8;
    version: u8;
    abi: u8;
    padding: [8]u8;
    type: u16;
    machine: u16;
    entry: u64;
    phoff: u64;         // program header offset
    shoff: u64;
    flags: u32;
    ehsize: u16;
    phentsize: u16;
    phnum: u16;
    shentsize: u16;
    shnum: u16;
    shstrndx: u16;
}

fun elf_load(buf: *u8, size: usize): int;           // returns 0 on success
fun elf_get_entry(buf: *u8): *void;                  // returns entry point
fun elf_load_segment(buf: *u8, phdr_idx: u32): int;  // load single segment
fun elf_verify(buf: *u8, size: usize): int;          // validate ELF magic
```

### 4.14 `use "syscall"` — System Call Interface

```ini
// Syscall handler initialization
fun syscall_init(): void;

// Syscall dispatch table
fun syscall_register(num: u32, handler: *fun(args: *u64): u64): void;
fun syscall_unregister(num: u32): void;

// User-to-kernel transition
fun syscall_enter(num: u32, arg1: u64, arg2: u64, arg3: u64): u64;

// Standard syscall numbers
enum syscall_num {
    EXIT = 0,
    READ = 1,
    WRITE = 2,
    OPEN = 3,
    CLOSE = 4,
    MMAP = 5,
    SLEEP = 6,
    YIELD = 7,
    GETPID = 8,
}
```

### 4.15 `use "ds"` — Data Structures

```ini
// Linked list (singly)
struct list_node {
    data: *void;
    next: *list_node;
}

fun list_create(): *list_node;
fun list_push(head: **list_node, data: *void): void;
fun list_pop(head: **list_node): *void;
fun list_remove(head: **list_node, data: *void): void;
fun list_find(head: *list_node, pred: *fun(data: *void): int): *list_node;

// Doubly linked list
struct dlist_node {
    data: *void;
    next: *dlist_node;
    prev: *dlist_node;
}

fun dlist_insert_after(node: *dlist_node, data: *void): *dlist_node;
fun dlist_remove(node: *dlist_node): void;

// Hash map (simple)
struct hashmap {
    buckets: [256]*hashmap_entry;
    size: u32;
}

fun hashmap_create(): *hashmap;
fun hashmap_put(map: *hashmap, key: *char, val: *void): void;
fun hashmap_get(map: *hashmap, key: *char): *void;
fun hashmap_remove(map: *hashmap, key: *char): void;

// Ring buffer
struct ringbuf {
    buf: *u8;
    head: u32;
    tail: u32;
    size: u32;
    count: u32;
}

fun ringbuf_create(size: u32): *ringbuf;
fun ringbuf_push(rb: *ringbuf, byte: u8): int;   // 0 = success, -1 = full
fun ringbuf_pop(rb: *ringbuf): int;              // -1 = empty, else byte
fun ringbuf_is_empty(rb: *ringbuf): int;
fun ringbuf_is_full(rb: *ringbuf): int;

// Bitmap
struct bitmap {
    data: *u8;
    size: usize;    // in bits
}

fun bitmap_create(size: usize): *bitmap;
fun bitmap_set(bm: *bitmap, idx: usize): void;
fun bitmap_clear(bm: *bitmap, idx: usize): void;
fun bitmap_test(bm: *bitmap, idx: usize): int;
fun bitmap_find_first(bm: *bitmap): usize;  // find first 0 bit
```

### 4.16 `use "fmt"` — Formatting

```ini
fun itoa(val: i64, buf: *char, base: u32): *char;
fun utoa(val: u64, buf: *char, base: u32): *char;
fun sprintf(buf: *char, fmt: *char, ...): u32;       // returns chars written
fun snprintf(buf: *char, size: usize, fmt: *char, ...): u32;
fun vsprintf(buf: *char, fmt: *char, args: *u64): u32;

fun hexdump(addr: *void, len: u32): void;
fun format_size(bytes: u64, buf: *char): *char;  // "1.5 MiB"
```

### 4.17 `use "math"` — Math

```ini
fun abs(x: i64): i64;
fun min(a: i64, b: i64): i64;
fun max(a: i64, b: i64): i64;
fun clamp(val: i64, lo: i64, hi: i64): i64;
fun div_round_up(x: u64, y: u64): u64;
fun align_up(x: u64, alignment: u64): u64;
fun align_down(x: u64, alignment: u64): u64;
fun is_power_of_two(x: u64): int;
fun log2(x: u64): u32;
fun pow(base: u64, exp: u64): u64;
fun rand(seed: *u32): u32;  // xorshift or LCG
```

### 4.18 `use "debug"` — Debugging

```ini
// Stack trace
fun backtrace(): void;
fun backtrace_frames(buf: *u64, max: u32): u32;  // returns frame count

// Panic
fun panic(msg: *char): void;       // prints msg, dumps registers, halts
fun panic_assert(cond: int, msg: *char): void;

// Register dump
fun dump_regs(): void;

// QEMU exit (for testing)
fun qemu_exit(code: u32): void;   // writes to QEMU debug port 0xF4
fun bochs_break(): void;          // B0xE — Bochs magic breakpoint

// Kernel logging
enum log_level {
    DEBUG = 0,
    INFO = 1,
    WARN = 2,
    ERROR = 3,
    FATAL = 4,
}

fun log_init(): void;
fun log_write(level: log_level, msg: *char): void;
fun log_set_level(level: log_level): void;
```

### 4.19 `use "boot"` — Boot Protocol

```ini
// Multiboot (v1 and v2)
struct multiboot_info {
    flags: u32;
    mem_lower: u32;
    mem_upper: u32;
    boot_device: u32;
    cmdline: *char;
    mods_count: u32;
    mods_addr: u32;
    elf_sections: u32;  // u32[4] — num, size, addr, shndx
    mmap_length: u32;
    mmap_addr: u32;
    drives_length: u32;
    drives_addr: u32;
    config_table: u32;
    boot_loader_name: *char;
    apm_table: u32;
    vbe_control_info: u32;
    vbe_mode_info: u32;
    vbe_mode: u16;
    vbe_interface_seg: u16;
    vbe_interface_off: u16;
    vbe_interface_len: u16;
    framebuffer_addr: u64;
    framebuffer_pitch: u32;
    framebuffer_width: u32;
    framebuffer_height: u32;
    framebuffer_bpp: u8;
    framebuffer_type: u8;
}

struct multiboot_mmap {
    size: u32;
    base_addr: u64;
    length: u64;
    type: u32;  // 1 = available, 2 = reserved, 3 = ACPI reclaimable, ...
}

fun multiboot_init(info: *multiboot_info): void;
fun multiboot_get_mmap(): *multiboot_mmap;
fun multiboot_get_mmap_count(): u32;
fun multiboot_get_cmdline(): *char;
fun multiboot_get_modules(): *void;

// Limine boot protocol
struct limine_request {
    id: [4]u64;
    revision: u64;
    response: *void;
}

fun limine_init(): void;
fun limine_get_framebuffer(): *fb_info;
fun limine_get_mmap(): *multiboot_mmap;
fun limine_get_kernel_address(): *void;

// Stivale / Stivale2
fun stivale_init(): void;
```

### 4.20 `use "smp"` — Symmetric Multiprocessing

```ini
struct cpu_info {
    apic_id: u32;
    is_bsp: int;        // 1 = bootstrap processor
    task_running: *task;
    idle_task: *task;
    stack_top: *u8;
    gdt_base: *void;
    idt_base: *void;
    cr3: *void;
}

fun smp_init(): void;
fun smp_cpu_count(): u32;
fun smp_current_cpu(): *cpu_info;
fun smp_broadcast_ipi(vector: u8): void;
fun smp_send_ipi(apic_id: u32, vector: u8): void;
fun smp_start_ap(apic_id: u32, entry: *void): void;  // send INIT/SIPI

// Atomic operations
fun atomic_add(ptr: *volatile u32, val: u32): u32;   // returns old value
fun atomic_sub(ptr: *volatile u32, val: u32): u32;
fun atomic_cmpxchg(ptr: *volatile u32, expected: u32, desired: u32): u32;
fun atomic_inc(ptr: *volatile u32): u32;
fun atomic_dec(ptr: *volatile u32): u32;
fun atomic_load(ptr: *volatile u32): u32;
fun atomic_store(ptr: *volatile u32, val: u32): void;
```

---

## 5. Phase 3 — Hardware Abstraction Libraries

### 5.1 x86_64 Architecture (`use "arch/x86_64"`)

```ini
// CPUID
fun cpuid(eax: u32, ecx: u32): (u32, u32, u32, u32);

// Page table manipulation
struct page_table_entry {
    present: u8;        // bit 0
    writable: u8;       // bit 1
    user: u8;           // bit 2
    write_through: u8;  // bit 3
    cache_disable: u8;  // bit 4
    accessed: u8;       // bit 5
    dirty: u8;          // bit 6
    huge: u8;           // bit 7
    global: u8;         // bit 8
    address: u64;       // bits 12-51 (physical page frame)
    nx: u8;             // bit 63 (no-execute)
}

// Segment registers
fun read_seg_cs(): u16;
fun read_seg_ds(): u16;
fun read_seg_ss(): u16;

// MSR convenience
enum msr {
    IA32_APIC_BASE = 0x1B,
    IA32_EFER = 0xC0000080,
    IA32_STAR = 0xC0000081,
    IA32_LSTAR = 0xC0000082,
    IA32_FMASK = 0xC0000084,
    IA32_TSC = 0x10,
}

// TSC (Time-Stamp Counter)
fun tsc_read(): u64;
fun tsc_calibrate(): u64;  // returns TSC frequency in Hz
fun tsc_nsleep(ns: u64): void;  // busy-wait using TSC
```

### 5.2 ARM64 Architecture (`use "arch/arm64"`)

```ini
// Exception levels
fun el_read(): u32;  // returns 0, 1, 2, or 3

// System registers
fun read_mpidr(): u64;    // CPU ID
fun read_sctlr(): u64;    // system control
fun write_sctlr(val: u64): void;
fun read_ttbr0(): u64;    // translation table base 0
fun write_ttbr0(val: u64): void;
fun read_ttbr1(): u64;    // translation table base 1
fun write_ttbr1(val: u64): void;

// MMU
fun mmu_enable(): void;
fun mmu_disable(): void;
fun dcache_enable(): void;
fun dcache_disable(): void;
fun icache_enable(): void;
fun icache_disable(): void;

// Interrupts
fun irq_enable(): void;   // MSR DAIFClr, #2
fun irq_disable(): void;  // MSR DAIFSet, #2
fun fiq_enable(): void;
fun fiq_disable(): void;

// Cache operations
fun dcache_flush_all(): void;
fun icache_flush_all(): void;
fun tlb_flush_all(): void;
```

### 5.3 RISC-V Architecture (`use "arch/riscv"`)

```ini
// Machine/ Supervisor/ User mode
fun read_mstatus(): u64;
fun write_mstatus(val: u64): void;
fun read_sstatus(): u64;
fun write_sstatus(val: u64): void;

// Trap handling
fun read_mtvec(): u64;
fun write_mtvec(val: u64): void;
fun read_stvec(): u64;
fun write_stvec(val: u64): void;

// Timer (mtime)
fun read_mtime(): u64;
fun read_mtimecmp(): u64;
fun write_mtimecmp(val: u64): void;

// Interrupt control
fun mie_enable(bit: u32): void;
fun mie_disable(bit: u32): void;
fun sie_enable(bit: u32): void;
fun sie_disable(bit: u32): void;
```

---

## 6. Phase 4 — Kernel Services

### 6.1 `use "kern"` — Kernel Core

```ini
// Kernel initialization
fun kernel_early(): void;     // called from _start — set up GDT, IDT, PMM
fun kernel_main(): void;      // called after early — init subsystems, start scheduler

// Kernel info
fun kernel_name(): *char;
fun kernel_version(): *char;
fun kernel_build_date(): *char;

// Module system
fun module_load(path: *char): int;
fun module_unload(name: *char): int;
fun module_list(): *char;     // returns newline-separated list
```

### 6.2 `use "dev"` — Device Driver Framework

```ini
struct device {
    name: *char;
    type: u32;       // PCI, USB, PLATFORM, etc.
    driver: *driver;
    next: *device;
}

struct driver {
    name: *char;
    probe: *fun(dev: *device): int;
    remove: *fun(dev: *device): void;
    next: *driver;
}

fun driver_register(drv: *driver): void;
fun driver_unregister(drv: *driver): void;
fun device_register(dev: *device): void;
fun device_find_by_name(name: *char): *device;
fun device_find_by_class(class: u32): *device;
```

### 6.3 `use "net"` — Networking Stack

```ini
// Ethernet
struct eth_frame {
    dst_mac: [6]u8;
    src_mac: [6]u8;
    ethertype: u16;
    payload: [u8];
}

// IPv4
struct ipv4_header {
    version_ihl: u8;
    dscp_ecn: u8;
    total_length: u16;
    identification: u16;
    flags_fragment: u16;
    ttl: u8;
    protocol: u8;
    header_checksum: u16;
    src: u32;
    dst: u32;
}

fun net_init(): void;
fun net_send(dev: *device, dst: *u8, proto: u16, data: *u8, len: u32): int;
fun net_receive(dev: *device, buf: *u8, max_len: u32): u32;
```

---

## 7. Phase 5 — Bootable Target

### Goal
Produce a bootable kernel binary (not just a freestanding ELF).

### 7.1 Multiboot Header

```ini
// In kernel entry file:
#[section(".multiboot")]
set mb_magic: u32 = 0x1BADB002;

#[section(".multiboot")]
set mb_flags: u32 = 0x00000003;  // align modules, provide memory map

#[section(".multiboot")]
set mb_checksum: u32 = 0 - (0x1BADB002 + 0x00000003);
```

### 7.2 Linker Script

```ld
/* kernel.ld — example linker script for x86_64 */
ENTRY(_start)

SECTIONS {
    . = 1M;  /* Load above 1MB (Multiboot convention) */

    .multiboot : {
        KEEP(*(.multiboot))
    }

    .text : {
        *(.text)
        *(.text.*)
    }

    .rodata : {
        *(.rodata)
        *(.rodata.*)
    }

    .data : {
        *(.data)
        *(.data.*)
    }

    .bss : {
        *(COMMON)
        *(.bss)
        *(.bss.*)
    }

    . = ALIGN(4096);
    kernel_end = .;
}
```

### 7.3 Build Command

```bash
insane --f kernel.insanity \
       --b kernel.elf \
       --freestanding \
       --target x86_64-elf \
       --linker kernel.ld \
       --arch x86_64 \
       --lib lib/
```

### 7.4 Output Formats

```bash
insane --f kernel.insanity --b kernel.elf          # ELF (Multiboot)
insane --f kernel.insanity --b kernel.bin --format raw  # Raw binary
insane --f kernel.insanity --b kernel.iso --format iso   # ISO 9660 with GRUB
```

---

## 8. Complete Library Reference

### Library Hierarchy

```
lib/
├── std/                       # Kernel standard library
│   ├── types.insanity         # Type definitions, constants
│   ├── io.insanity            # Port I/O, MMIO, serial, console
│   ├── mem.insanity           # PMM, VMM, heap, memcpy/memset
│   ├── cpu.insanity           # CPU control, MSRs, CRs
│   ├── intr.insanity          # IDT, PIC, APIC, ISR management
│   ├── task.insanity          # Context switch, scheduler, spinlocks
│   ├── time.insanity          # PIT, HPET, APIC timer, sleep
│   ├── gdt.insanity           # GDT, TSS
│   ├── pci.insanity           # PCI bus enumeration and config
│   ├── acpi.insanity          # ACPI tables, shutdown, reboot
│   ├── fb.insanity            # Framebuffer graphics
│   ├── elf.insanity           # ELF loader
│   ├── syscall.insanity       # System call interface
│   ├── fmt.insanity           # String formatting, itoa, sprintf
│   ├── math.insanity          # Math utilities
│   ├── debug.insanity         # Panic, backtrace, logging
│   └── boot.insanity          # Multiboot, Limine, Stivale
│
├── ds/                        # Data structures
│   ├── list.insanity          # Singly/doubly linked list
│   ├── hashmap.insanity       # Hash map
│   ├── ringbuf.insanity       # Ring buffer
│   └── bitmap.insanity        # Bitmap
│
├── fs/                        # File systems
│   ├── vfs.insanity           # Virtual file system
│   ├── devfs.insanity         # Device file system
│   ├── ext2.insanity          # ext2 filesystem driver
│   └── fat32.insanity         # FAT32 filesystem driver
│
├── dev/                       # Device drivers
│   ├── framework.insanity     # Device/driver model
│   ├── uart.insanity          # 16550 UART driver
│   ├── keyboard.insanity      # PS/2 keyboard driver
│   ├── ahci.insanity          # AHCI SATA driver
│   ├── nvme.insanity          # NVMe driver
│   ├── e1000.insanity         # Intel e1000 NIC driver
│   └── virtio.insanity        # VirtIO (block, net, console)
│
├── net/                       # Networking
│   ├── core.insanity          # Net core, buffers, DMA
│   ├── eth.insanity           # Ethernet framing
│   ├── ipv4.insanity          # IPv4
│   ├── udp.insanity           # UDP
│   ├── tcp.insanity           # TCP
│   ├── arp.insanity           # ARP
│   └── dhcp.insanity          # DHCP client
│
├── arch/                      # Architecture-specific
│   ├── x86_64.insanity        # x86_64 CPU control, page tables, TSC
│   ├── arm64.insanity         # ARM64 system registers, MMU, cache
│   └── riscv.insanity         # RISC-V trap handling, timer
│
└── kern/                      # Kernel core services
    ├── init.insanity          # Kernel boot sequence
    ├── modules.insanity       # Module loading
    └── version.insanity       # Version info
```

### Full Use Statement Reference

```ini
use "std/types";
use "std/io";
use "std/mem";
use "std/cpu";
use "std/intr";
use "std/task";
use "std/time";
use "std/gdt";
use "std/pci";
use "std/acpi";
use "std/fb";
use "std/elf";
use "std/syscall";
use "std/fmt";
use "std/math";
use "std/debug";
use "std/boot";
use "ds/list";
use "ds/hashmap";
use "ds/ringbuf";
use "ds/bitmap";
use "fs/vfs";
use "fs/devfs";
use "fs/ext2";
use "fs/fat32";
use "dev/framework";
use "dev/uart";
use "dev/keyboard";
use "dev/ahci";
use "dev/nvme";
use "dev/e1000";
use "dev/virtio";
use "net/core";
use "net/eth";
use "net/ipv4";
use "net/udp";
use "net/tcp";
use "net/arp";
use "net/dhcp";
use "arch/x86_64";
use "arch/arm64";
use "arch/riscv";
use "kern/init";
use "kern/modules";
```

---

## 9. Example: Minimal Kernel

### `kernel.insanity`

```ini
use "std/types";
use "std/io";
use "std/mem";
use "std/intr";
use "std/gdt";
use "std/boot";
use "std/debug";
use "std/fb";
use "arch/x86_64";

// Multiboot header
#[section(".multiboot")]
set MB_MAGIC: u32 = 0x1BADB002;

#[section(".multiboot")]
set MB_FLAGS: u32 = 0x00000003;

#[section(".multiboot")]
set MB_CHECKSUM: u32 = 0 - (0x1BADB002 + 0x00000003);

// Framebuffer info
set fb: std/fb.fb_info;

// Kernel entry point
fun kernel_early(magic: u32, mb_info: *std/boot.multiboot_info): void {
    // Validate multiboot
    if magic != 0x2BADB002 {
        panic("not booted by Multiboot");
    }

    // Set up GDT and IDT
    std/gdt.gdt_init();
    std/intr.idt_init();
    
    // Initialize physical memory manager
    std/mem.pmm_init(
        std/boot.multiboot_get_mmap(),
        std/boot.multiboot_get_mmap_count()
    );

    // Set up framebuffer
    std/boot.multiboot_get_framebuffer(&fb);
    std/fb.fb_init(&fb);
    std/fb.fb_clear(0x000000);

    // Enable interrupts
    std/intr.sti();

    // Print to framebuffer
    std/fb.fb_draw_string(10, 10, "Insanity Kernel v0.1", 0xFFFFFF, 0x000000);
    std/fb.fb_draw_string(10, 30, "Bare metal from scratch", 0x00FF00, 0x000000);

    // Print to serial
    std/io.com_puts(0x3F8, "Kernel initialized successfully\n");

    // Halt
    loop {
        std/cpu.halt();
    }
}

fun _start(): void {
    // _start is called by the bootloader
    // magic (eax) and mb_info (ebx) are passed by Multiboot
    asm("mov %%edi, %0" : "=r" (magic));
    asm("mov %%esi, %0" : "=r" (mb_info));
    
    kernel_early(magic, mb_info);
}
```

### Build

```bash
insane --f kernel.insanity \
       --b kernel.elf \
       --freestanding \
       --linker kernel.ld \
       --target x86_64-elf

# Boot with QEMU
qemu-system-x86_64 -kernel kernel.elf -serial stdio
```

---

## 10. Toolchain Requirements

### Compiler Features Needed

| Feature | Phase | Priority |
|---------|-------|----------|
| User-defined functions (`fun`) | 0 | Critical |
| `void` return type | 0 | Critical |
| `return` statement | 0 | Critical |
| `--freestanding` flag | 0 | Critical |
| Custom linker script support | 0 | Critical |
| `*T` pointer type | 1 | Critical |
| Pointer dereference (`*ptr`) | 1 | Critical |
| Address-of operator (`&`) | 1 | Critical |
| `u8/u16/u32/u64/i8/i16/i64` types | 1 | Critical |
| `struct` | 1 | Critical |
| `asm` intrinsic | 1 | Critical |
| `volatile` qualifier | 1 | Critical |
| `#[attribute]` syntax | 1 | Critical |
| `as` type casting | 1 | Critical |
| `while` loop | 1 | High |
| `break`/`continue` | 1 | High |
| Arrays `[N]T` | 1 | High |
| `enum` | 1 | High |
| Pointer arithmetic | 1 | High |
| `switch`/`case` | 1 | Medium |
| `use` import system | 2 | Critical |
| Library lookup paths | 2 | Critical |
| `for` loop | 2 | Medium |
| `union` | 2 | Medium |
| `--target` cross-compilation | 2 | High |
| `--format bin/iso` output | 5 | Medium |
| `debug` info generation | 3 | Low |

### Implementation Strategy

**Phase 0** is the most critical — without functions, pointers, and freestanding mode, no kernel work is possible. The compiler already has the LLVM infrastructure; it needs:

1. Function definitions with parameters/returns → LLVM `define` with arguments
2. Pointers → LLVM pointer types (`T*`), `load`/`store` with typed pointers
3. `--freestanding` → skip `printf`/`malloc`/`free` declarations, skip `-lc` linking
4. Linker script → pass `-T` to `cc` or invoke `ld` directly

**Phase 1** builds the data model. The current type system has only `int`/`float`/`bool`/`str`/`mem`. For kernel work we need the full C-compatible type hierarchy. LLVM already has `i8`, `i16`, `i32`, `i64`, `float`, `double` — it's a matter of mapping Insanity types to LLVM types (which inkwell already supports).

**Phase 2+** is pure library work — implementing each `use "..."` module as `.insanity` source files using the features from Phases 0-1. This is where the bulk of the effort goes, but it's standard library development rather than compiler engineering.

---

*"The kernel is where the pointers live."*

*Insanity v2 — from application to bare metal.*
