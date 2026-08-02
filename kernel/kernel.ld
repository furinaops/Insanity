ENTRY(_bootstrap32)

PHDRS {
    text PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4);
    data PT_LOAD FLAGS(6);
    note PT_NOTE;
}

SECTIONS {
    . = 1M;

    .multiboot : {
        KEEP(*(.multiboot))
    } :text

    .note.Xen : {
        LONG(4)
        LONG(8)
        LONG(18)
        BYTE(0x58) BYTE(0x65) BYTE(0x6e) BYTE(0x00)
        . = ALIGN(8);
        QUAD(_bootstrap32)
    } :note

    .text : {
        KEEP(*(.text.boot32))
        *(.text)
        *(.text.*)
    } :text

    .rodata : {
        *(.rodata)
        *(.rodata.*)
    } :rodata

    .data : {
        *(.data)
        *(.data.*)
    } :data

    .bss : {
        *(COMMON)
        *(.bss)
        *(.bss.*)
    } :data

    . = ALIGN(4096);
    kernel_end = .;
}
