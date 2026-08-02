/*
 * boot32.S - 32-bit bootstrap for the Insanity kernel.
 *
 * Entered in 32-bit protected mode by the bootloader (GRUB via multiboot2,
 * or QEMU via its PVH loader). Sets up identity-mapped 2MiB paging, enables
 * long mode, loads a 64-bit GDT and far-jumps to the 64-bit kernel entry
 * `_start` (defined in kernel.insanity).
 */
    .code32
    .section .text.boot32, "ax"
    .globl _bootstrap32
_bootstrap32:
    /* Set up an early stack in .bss and preserve the boot protocol
       registers (EAX = magic, EBX = boot info pointer). */
    movl    $stack_top, %esp
    pushl   %eax
    pushl   %ebx

    /* pml4[0] = pdpt | present|rw */
    movl    $pdpt, %eax
    orl     $0x3, %eax
    movl    %eax, pml4 + 0

    /* pdpt[0] = pd | present|rw */
    movl    $pd, %eax
    orl     $0x3, %eax
    movl    %eax, pdpt + 0

    /* Fill pd with 512 2MiB pages (identity map the first 1GiB) */
    movl    $pd, %edi
    movl    $512, %ecx
    movl    $0, %eax
1:
    movl    %eax, (%edi)
    orl     $0x83, (%edi)
    addl    $0x200000, %eax
    addl    $8, %edi
    decl    %ecx
    jnz     1b

    /* CR3 = pml4 */
    movl    $pml4, %eax
    movl    %eax, %cr3

    /* Enable PAE */
    movl    %cr4, %eax
    orl     $0x20, %eax
    movl    %eax, %cr4

    /* EFER.LME = 1 */
    movl    $0xC0000080, %ecx
    rdmsr
    orl     $0x100, %eax
    wrmsr

    /* Enable paging */
    movl    %cr0, %eax
    orl     $0x80000001, %eax
    movl    %eax, %cr0

    /* Load the 64-bit GDT */
    lgdt    gdt_desc

    /* Load flat data segments */
    movw    $0x10, %cx
    movw    %cx, %ss
    movw    %cx, %ds
    movw    %cx, %es
    movw    %cx, %fs
    movw    %cx, %gs

    /* Restore the boot protocol registers (EAX = magic, EBX = info) */
    popl    %ebx
    popl    %eax

    /* Far jump to the 64-bit kernel entry (selector 0x08 = 64-bit code) */
    ljmp    $0x08, $_start

    .balign 8
gdt_desc:
    .word   gdt_end - gdt - 1
    .long   gdt
gdt:
    .quad   0x0000000000000000
    .quad   0x00af9a000000ffff
    .quad   0x00cf92000000ffff
gdt_end:

    .section .bss
    .balign 4096
    .globl pml4
pml4:
    .skip 4096
    .globl pdpt
pdpt:
    .skip 4096
    .globl pd
pd:
    .skip 4096
    .balign 16
stack_bottom:
    .skip 16384
    .globl stack_top
stack_top:
