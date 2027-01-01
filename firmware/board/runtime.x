/* Keep the bootloader's mapping and reserve the X3 executor stack at the top. */
SECTIONS {
  .boot_memo (NOLOAD) : ALIGN(4) { *(.boot_memo) } > RWDATA
  .heap (NOLOAD) : ALIGN(16) {
    __heap_start = .;
    . = ORIGIN(RWDATA) + LENGTH(RWDATA) - 65536;
    __heap_end = .;
  } > RWDATA
} INSERT BEFORE .stack;

SECTIONS {
  .init_array : ALIGN(4) {
    __init_array_start = .;
    KEEP(*(SORT_BY_INIT_PRIORITY(.init_array.*)))
    KEEP(*(.init_array))
    __init_array_end = .;
  } > RODATA
} INSERT AFTER .rodata;
ASSERT(DEFINED(_rotext_reserved_start) ? __init_array_end <= 0x3c000000 + (_rotext_reserved_start - 0x42000000) - 0x20 : 1,
       "constructor table crossed the next flash page")
