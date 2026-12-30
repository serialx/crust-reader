#if defined(__riscv) && !defined(__riscv_atomic)
extern int __real___cxa_guard_acquire(void* guard);

int __wrap___cxa_guard_acquire(void* guard) {
  // On the single-core C3, ESP-IDF sets byte zero only after construction and never clears it.
  // Leave first use and pending initialization to its mutex.
  if (__atomic_load_n((unsigned char*)guard, __ATOMIC_ACQUIRE)) return 0;
  return __real___cxa_guard_acquire(guard);
}
#endif
