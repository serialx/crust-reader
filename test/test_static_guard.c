int __wrap___cxa_guard_acquire(void* guard);

static int calls, result;
static void* argument;

int __real___cxa_guard_acquire(void* guard) {
  ++calls;
  argument = guard;
  return result;
}

int main(void) {
  unsigned char guard[] = {2, 0};
  result = 1;
  if (__wrap___cxa_guard_acquire(guard) != 0 || calls != 0) return 1;

  // No emulator case forces a second task into an unfinished constructor.
  // Testing the pending byte instead of ready would let that task through.
  guard[0] = 0;
  for (int pending = 0; pending <= 1; ++pending) {
    guard[1] = pending;
    for (result = 0; result <= 1; ++result) {
      calls = 0;
      argument = 0;
      if (__wrap___cxa_guard_acquire(guard) != result || calls != 1 || argument != guard) return 2;
    }
  }
  return 0;
}
