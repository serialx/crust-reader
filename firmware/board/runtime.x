/* Keep the bootloader's mapping and reserve the X3 executor stack at the top. */
SECTIONS {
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

/* esp-bootloader-esp-idf reserves only .flash.appdesc and .rodata* in
   the shared DROM/IROM window. Account for the C++ tail before it rounds
   the text start to the next MMU page, including section alignment. */
SECTIONS {
  .guest_reserved (NOLOAD) : {
    . += SIZEOF(.gcc_except_table) + SIZEOF(.init_array) + SIZEOF(.fini_array) + 16;
  } > ROTEXT
} INSERT BEFORE .rotext_dummy;

ASSERT(__guest_end <= 0x3c000000 + (_rotext_reserved_start - 0x42000000) - 0x20,
       "guest data crossed the next flash page")
