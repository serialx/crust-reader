/* The bootloader script groups radio archives before collecting bare
   .literal separately from .text. GCC's unwinder also uses bare pools.
   Keep them with their instructions, within Xtensa's L32R reach. */
SECTIONS {
  .gcc_text : ALIGN(4) {
    *libgcc.a:(.literal .text .literal.* .text.*)
  } > ROTEXT
} INSERT AFTER .rotext_dummy;
