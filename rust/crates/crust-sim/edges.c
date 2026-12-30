#include <qemu-plugin.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
QEMU_PLUGIN_EXPORT int qemu_plugin_version = QEMU_PLUGIN_VERSION;
static FILE* out;
#ifdef SAMPLE
static FILE* trace;
static struct qemu_plugin_register* ra;
#endif
static struct qemu_plugin_register* a0;
static GByteArray* buf;

// The X3 has one CPU. Sample its return register just before the busy callback returns.
static void init(unsigned cpu, void* arg) {
  GArray* regs = qemu_plugin_get_registers();
  for (unsigned i = 0; i < regs->len; i++) {
    qemu_plugin_reg_descriptor row = g_array_index(regs, qemu_plugin_reg_descriptor, i);
#ifdef SAMPLE
    if (!strcmp(row.name, "ra")) ra = row.handle;
#endif
    if (!strcmp(row.name, "a0")) a0 = row.handle;
  }
  g_array_free(regs, TRUE);
  buf = g_byte_array_new();
}
static void busy(unsigned cpu, void* arg) {
  g_byte_array_set_size(buf, 0);
  if (!a0 || !qemu_plugin_read_register(a0, buf) || buf->len != 4) abort();
  fprintf(out, "%u ", (unsigned)buf->data[0]);
}
#ifdef SAMPLE
static unsigned reg(struct qemu_plugin_register* r) {
  g_byte_array_set_size(buf, 0);
  if (!r || !qemu_plugin_read_register(r, buf) || buf->len != 4) abort();
  return (unsigned)buf->data[0] | (unsigned)buf->data[1] << 8 | (unsigned)buf->data[2] << 16 |
         (unsigned)buf->data[3] << 24;
}
static void stamp(unsigned cpu, void* arg) {
  unsigned pc = (unsigned)(uintptr_t)arg;
  unsigned caller = reg(ra);
  fprintf(trace, "%c %08x %u\n", pc == NOW ? 'N' : pc == RET ? 'R' : 'S', caller, pc == NOW ? 0 : reg(a0));
}
#endif
static void translated(struct qemu_plugin_tb* tb, void* arg) {
  for (size_t i = 0; i < qemu_plugin_tb_n_insns(tb); i++) {
    struct qemu_plugin_insn* ins = qemu_plugin_tb_get_insn(tb, i);
#ifdef SAMPLE
    uint64_t pc = qemu_plugin_insn_vaddr(ins);
    if (pc == NOW || pc == RET || pc == SAMPLE)
      qemu_plugin_register_vcpu_insn_exec_cb(ins, stamp, QEMU_PLUGIN_CB_R_REGS, (void*)(uintptr_t)pc);
#endif
    if (qemu_plugin_insn_vaddr(ins) == BUSY_RETURN)
      qemu_plugin_register_vcpu_insn_exec_cb(ins, busy, QEMU_PLUGIN_CB_R_REGS, NULL);
  }
}
static void finish(void* arg) {
  if (buf) g_byte_array_unref(buf);
#ifdef SAMPLE
  fclose(trace);
#endif
  fclose(out);
}
QEMU_PLUGIN_EXPORT int qemu_plugin_install(qemu_plugin_id_t id, const qemu_info_t* info, int argc, char** argv) {
  if (argc != 1 || strncmp(argv[0], "out=", 4) || !(out = fopen(argv[0] + 4, "wb"))) return -1;
#ifdef SAMPLE
  char path[4096];
  if (snprintf(path, sizeof(path), "%s.clock", argv[0] + 4) >= sizeof(path) || !(trace = fopen(path, "wb"))) return -1;
  setvbuf(trace, NULL, _IOLBF, 0);
#endif
  qemu_plugin_register_vcpu_init_cb(id, init, NULL);
  qemu_plugin_register_vcpu_tb_trans_cb(id, translated, NULL);
  qemu_plugin_register_atexit_cb(id, finish, NULL);
  return 0;
}
