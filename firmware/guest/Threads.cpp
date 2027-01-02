// GCC's C++ runtime uses the newlib pthread ABI for once flags and local
// static guards. Bind only that ABI here. esp-rtos owns the actual locks.
#include <pthread.h>

#include <cerrno>
extern "C" void board_signal(BoardLock*);

namespace {
struct Critical {
  BoardGuard guard;
  Critical() { board_enter(&guard); }
  ~Critical() { board_leave(&guard); }
};
BoardLock access(pthread_mutex_t* mutex) {
  static_assert(sizeof(*mutex) == sizeof(void*));
  {
    Critical locked;
    if (*mutex != PTHREAD_MUTEX_INITIALIZER && *mutex != 0) return {reinterpret_cast<void*>(*mutex)};
  }
  BoardLock next{};
  board_recursive(&next);
  {
    Critical locked;
    if (*mutex == PTHREAD_MUTEX_INITIALIZER || !*mutex) {
      *mutex = reinterpret_cast<uintptr_t>(next.handle);
      return next;
    }
  }
  board_lock_drop(&next);
  return {reinterpret_cast<void*>(*mutex)};
}
struct Wait {
  BoardLock signal;
  Wait* next;
};
Wait* waiters(pthread_cond_t* condition) {
  return *condition == PTHREAD_COND_INITIALIZER ? nullptr : reinterpret_cast<Wait*>(*condition);
}
}  // namespace
extern "C" {
int pthread_mutex_init(pthread_mutex_t* m, const pthread_mutexattr_t*) {
  *m = PTHREAD_MUTEX_INITIALIZER;
  return 0;
}
int pthread_mutex_destroy(pthread_mutex_t* m) {
  if (*m != PTHREAD_MUTEX_INITIALIZER && *m) {
    BoardLock lock{reinterpret_cast<void*>(*m)};
    board_lock_drop(&lock);
    *m = 0;
  }
  return 0;
}
int pthread_mutexattr_init(pthread_mutexattr_t* attr) {
  *attr = {};
  return 0;
}
int pthread_mutexattr_settype(pthread_mutexattr_t*, int) { return 0; }
int pthread_mutexattr_destroy(pthread_mutexattr_t*) { return 0; }
int pthread_mutex_lock(pthread_mutex_t* m) {
  auto lock = access(m);
  return board_lock_take(&lock, UINT32_MAX) ? 0 : EINVAL;
}
int pthread_mutex_trylock(pthread_mutex_t* m) {
  auto lock = access(m);
  return board_lock_take(&lock, 0) ? 0 : EBUSY;
}
int pthread_mutex_unlock(pthread_mutex_t* m) {
  auto lock = access(m);
  board_lock_give(&lock);
  return 0;
}
int pthread_once(pthread_once_t* once, void (*init)()) {
  static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
  if (int err = pthread_mutex_lock(&lock)) return err;
  if (!once->init_executed) {
    init();
    once->init_executed = 1;
  }
  return pthread_mutex_unlock(&lock);
}
int pthread_cond_init(pthread_cond_t* c, const pthread_condattr_t*) {
  *c = 0;
  return 0;
}
int pthread_cond_broadcast(pthread_cond_t* c) {
  Wait* list;
  {
    Critical locked;
    list = waiters(c);
    *c = 0;
  }
  while (list) {
    auto* next = list->next;
    board_lock_give(&list->signal);
    list = next;
  }
  return 0;
}
int pthread_cond_wait(pthread_cond_t* c, pthread_mutex_t* m) {
  Wait self{};
  board_signal(&self.signal);
  {
    Critical locked;
    self.next = waiters(c);
    *c = reinterpret_cast<uintptr_t>(&self);
  }
  pthread_mutex_unlock(m);
  board_lock_take(&self.signal, UINT32_MAX);
  board_lock_drop(&self.signal);
  return pthread_mutex_lock(m);
}
}
