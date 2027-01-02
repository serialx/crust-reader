/* esp-bootloader-esp-idf reserves only .flash.appdesc and .rodata* in
   the shared DROM/IROM window. Include the Xtensa unwind header and
   C++ tables before rounding the text start to the next MMU page. */
SECTIONS {
  .guest_reserved (NOLOAD) : {
    . += SIZEOF(.eh_frame_hdr);
    . += SIZEOF(.gcc_except_table) + SIZEOF(.init_array) + SIZEOF(.fini_array) + 16;
  } > ROTEXT
} INSERT BEFORE .rotext_dummy;

ASSERT(__guest_end <= 0x3c000000 + (_rotext_reserved_start - 0x42000000) - 0x20,
       "guest data crossed the next flash page")
