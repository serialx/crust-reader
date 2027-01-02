/* The Xtensa GCC unwinder uses bare .literal and .text. Place
   them together alongside the HAL radio archives inside .text. */
*libgcc.a:(.literal .text .literal.* .text.*)
