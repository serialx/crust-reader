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
  .gcc_except_table : ALIGN(4) {
    *(.gcc_except_table .gcc_except_table.*)
  } > RODATA
  .init_array : ALIGN(4) {
    __init_array_start = .;
    KEEP(*(SORT_BY_INIT_PRIORITY(.init_array.*)))
    KEEP(*(.init_array))
    __init_array_end = .;
  } > RODATA
  .fini_array : ALIGN(4) {
    *(.fini_array .fini_array.*)
    __guest_end = .;
  } > RODATA
} INSERT AFTER .rodata.wifi;
