// Mark every C3 instruction that QEMU translates to run it: one bit per halfword.
#include <qemu-plugin.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

QEMU_PLUGIN_EXPORT int qemu_plugin_version = QEMU_PLUGIN_VERSION;
// Flash code, then internal RAM code. core_set.py reads the same two ranges.
enum { FLASH = 0x42000000, FLASH_SIZE = 0x800000, IRAM = 0x40370000, IRAM_SIZE = 0x80000 };
static unsigned char seen[(FLASH_SIZE + IRAM_SIZE) / 16];
static char path[4096];

static void translated(struct qemu_plugin_tb* block, void* data) {
  const size_t count = qemu_plugin_tb_n_insns(block);
  for (size_t i = 0; i < count; i++) {
    const uint64_t address = qemu_plugin_insn_vaddr(qemu_plugin_tb_get_insn(block, i));
    uint64_t offset;
    if (address >= FLASH && address < (uint64_t)FLASH + FLASH_SIZE) {
      offset = address - FLASH;
    } else if (address >= IRAM && address < (uint64_t)IRAM + IRAM_SIZE) {
      offset = address - IRAM + FLASH_SIZE;
    } else {
      continue;
    }
    seen[offset / 16] |= 1u << (offset / 2 % 8);
  }
}

static void finish(void* data) {
  FILE* file = fopen(path, "wb");
  if (!file) return;
  fwrite(seen, 1, sizeof seen, file);
  fclose(file);
}

QEMU_PLUGIN_EXPORT int qemu_plugin_install(qemu_plugin_id_t id, const qemu_info_t* info, int argc, char** argv) {
  for (int i = 0; i < argc; i++) {
    if (!strncmp(argv[i], "out=", 4)) snprintf(path, sizeof path, "%s", argv[i] + 4);
  }
  if (!path[0]) return -1;
  qemu_plugin_register_vcpu_tb_trans_cb(id, translated, NULL);
  qemu_plugin_register_atexit_cb(id, finish, NULL);
  return 0;
}
