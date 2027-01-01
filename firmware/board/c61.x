/* The two flash segments share one MMU. A four-byte gap in the HAL
 * script can put them on the same virtual page at different file offsets.
 * Reserve the last partial page for DROM before mapping instructions. */
SECTIONS {
  .irom_gap (NOLOAD) : { . = ALIGN(0x10000) + 0x20; } > ROM
} INSERT BEFORE .text;
