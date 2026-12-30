// Single-core X3, eink-qemu 0.12.0 on macOS. Observe SPI2 as in panel_reference/wire.c.
#include <mach-o/dyld.h>
#include <qemu-plugin.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

QEMU_PLUGIN_EXPORT int qemu_plugin_version = QEMU_PLUGIN_VERSION;
static FILE* out;
static void* (*getCpu)(int);
static uint64_t (*progress)(void*);
static uint64_t (*rawClock)(void);
static void (*stall)(void*, uint64_t);
static void* cpu;
static uint64_t total, penalty;
static unsigned cache[64][8];

typedef struct {
  unsigned start, size;
  uint64_t charge, entries;
} Range;
static Range ranges[32];
static unsigned count;

static void snapshot(void) {
  if (!count) return;
  fprintf(out, "W %llu", total);
  for (unsigned i = 0; i < count; ++i) fprintf(out, " %llu/%llu", ranges[i].charge, ranges[i].entries);
  fputc('\n', out);
}

// Charge the complete block on entry, including a possible MMIO re-entry.
// A line hit moves to the front of its set. Only flash code incurs misses.
static void execute(unsigned index, void* data) {
  uintptr_t block = (uintptr_t)data;
  unsigned pc = block, n = (block >> 32) & 0xffff;
  unsigned symbol = (block >> 48) & 255;
  total += n;
  if (symbol) {
    Range* r = &ranges[symbol - 1];
    r->charge += n;
    r->entries += pc == r->start;
  }
  if (pc < 0x42000000 || pc >= 0x42800000) return;
  for (unsigned line = pc / 32; line <= ((block >> 56) + pc / 32); ++line) {
    unsigned* set = cache[line % 64];
    unsigned i = 0;
    while (i < 8 && set[i] != line) ++i;
    if (i == 8) {
      stall(cpu, penalty);
      i = 7;
    }
    while (i) {
      set[i] = set[i - 1];
      --i;
    }
    set[0] = line;
  }
}

enum { PANEL = 1 << 21, CARD = 1 << 12, DC = 1 << 4 };
static unsigned gpio, enable, fifo[16], bytes, channel;
static unsigned length, dc;
static char device;
static uint64_t first, last;
static unsigned char prefix[8];

static void flushGroup(void) {
  if (!length) return;
  fprintf(out, "%c %llu %llu 0 0 0 0 %u 0 %u 0 ", device, first, last, dc, length);
  for (unsigned i = 0; i < length && i < 8; ++i) fprintf(out, "%02x", prefix[i]);
  fputc('\n', out);
  length = 0;
}

static void transfer(unsigned pins) {
  if ((pins & PANEL) && (pins & CARD)) return;
  if (bytes == 0 || bytes > 64) abort();
  last = progress(cpu);
  if (!length) {
    first = last;
    device = pins & PANEL ? 'S' : 'P';
    dc = !!(pins & DC);
  }
  for (unsigned i = 0; i < bytes && length + i < 8; ++i) prefix[length + i] = fifo[i / 4] >> (8 * (i % 4));
  length += bytes;
}

static void observe(unsigned index, qemu_plugin_meminfo_t info, uint64_t addr, void* arg) {
  if (addr < 0x60004004 || addr > 0x6004002c) return;
  if (!qemu_plugin_mem_is_store(info)) {
    static int power = -1, busy = -1, adc[3] = {-1, -1, -1};
    if (addr == 0x6000403c) {
      unsigned v = qemu_plugin_mem_get_value(info).data.u32;
      int p = (v >> 3) & 1, b = (v >> 6) & 1;
      if (busy != b) {
        busy = b;
        fprintf(out, "B %llu %llu %llu %d\n", progress(cpu), rawClock(), total, b);
        snapshot();
      }
      if (power != p) {
        power = p;
        fprintf(out, "K %llu %llu %d\n", progress(cpu), total, p);
        fprintf(out, "C %llu %llu\n", progress(cpu), rawClock());
        snapshot();
      }
    } else if (addr == 0x6004002c && (channel == 1 || channel == 2)) {
      int v = qemu_plugin_mem_get_value(info).data.u32 & 4095;
      if (adc[channel] != v) {
        adc[channel] = v;
        fprintf(out, "A %llu %llu %u %d\n", progress(cpu), total, channel, v);
        fprintf(out, "C %llu %llu\n", progress(cpu), rawClock());
        snapshot();
      }
    }
    return;
  }
  unsigned pins = gpio | ~enable;
  unsigned v = qemu_plugin_mem_get_value(info).data.u32;
  switch (addr) {
    case 0x60004004:
      gpio = v;
      break;
    case 0x60004008:
      gpio |= v;
      break;
    case 0x6000400c:
      gpio &= ~v;
      break;
    case 0x60004020:
      enable = v;
      break;
    case 0x60004024:
      enable |= v;
      break;
    case 0x60004028:
      enable &= ~v;
      break;
    case 0x60040020:
      channel = (v >> 25) & 15;
      return;
    case 0x6002401c:
      bytes = (1 + (v & 0x3ffff)) / 8;
      return;
    case 0x60024000:
      if (v & (1 << 24)) transfer(pins);
      return;
    default:
      if (addr >= 0x60024098 && addr <= 0x600240d4) fifo[(addr - 0x60024098) / 4] = v;
      return;
  }
  if ((pins ^ (gpio | ~enable)) & (PANEL | DC | CARD)) flushGroup();
}

static void translate(struct qemu_plugin_tb* tb, void* arg) {
  if (!cpu) cpu = getCpu(0);
  uint64_t pc = qemu_plugin_tb_vaddr(tb);
  size_t n = qemu_plugin_tb_n_insns(tb);
  struct qemu_plugin_insn* end = qemu_plugin_tb_get_insn(tb, n - 1);
  uint64_t lines = (qemu_plugin_insn_vaddr(end) + qemu_plugin_insn_size(end) - 1) / 32 - pc / 32;
  uintptr_t block = pc | (n << 32) | (lines << 56);
  for (uintptr_t i = 0; i < count; ++i) {
    if (pc - ranges[i].start < ranges[i].size) block |= (i + 1) << 48;
  }
  qemu_plugin_register_vcpu_tb_exec_cb(tb, execute, QEMU_PLUGIN_CB_NO_REGS, (void*)block);
  for (size_t i = 0; i < n; ++i) {
    qemu_plugin_register_vcpu_mem_cb(qemu_plugin_tb_get_insn(tb, i), observe, QEMU_PLUGIN_CB_NO_REGS,
                                     QEMU_PLUGIN_MEM_RW, NULL);
  }
}

static void finish(void* arg) {
  flushGroup();
  fclose(out);
}

QEMU_PLUGIN_EXPORT int qemu_plugin_install(qemu_plugin_id_t id, const qemu_info_t* host, int argc, char** options) {
  if (argc != 7) return -1;
  const char* argv[7];
  for (int i = 0; i < 7; ++i) {
    if (!strchr(options[i], '=')) return -1;
    argv[i] = strchr(options[i], '=') + 1;
  }
  // The pinned executable has local clock symbols. nm supplies their unslid addresses.
  intptr_t slide = _dyld_get_image_vmaddr_slide(0);
  getCpu = (void*)(slide + strtoull(argv[0], NULL, 16));
  progress = (void*)(slide + strtoull(argv[1], NULL, 16));
  rawClock = (void*)(slide + strtoull(argv[2], NULL, 16));
  stall = (void*)(slide + strtoull(argv[3], NULL, 16));
  FILE* input = fopen(argv[4], "r");
  if (!input) return -1;
  while (count < 32 && fscanf(input, "%x %x", &ranges[count].start, &ranges[count].size) == 2) ++count;
  fclose(input);
  out = fopen(argv[5], "w");
  if (!out || sscanf(argv[6], "%llu", &penalty) != 1) return -1;
  qemu_plugin_register_vcpu_tb_trans_cb(id, translate, NULL);
  qemu_plugin_register_atexit_cb(id, finish, NULL);
  return 0;
}
