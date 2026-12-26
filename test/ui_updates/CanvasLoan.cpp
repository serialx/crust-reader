// A worker must not reclaim the command bank or its labels during delivery.
#include <xp_ui_updates.h>

#include <atomic>
#include <cassert>
#include <cstdio>
#include <cstring>
#include <future>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

#define FREEINK_DRIVER_UC8253_X3 1
#define CONFIG_IDF_TARGET_ESP32C3 1
#define CROSSPOINT_VERSION "2.1.0"
#define LOG_ERR(...) ((void)0)
constexpr int portMAX_DELAY = -1;
using StaticSemaphore_t = std::recursive_mutex;
using SemaphoreHandle_t = StaticSemaphore_t*;
// L/l and W/w are recursive take/give on the replay and worker threads.
// V visits borrowed rows, D detaches storage and F forgets the displayed source.
static std::string events;
static std::promise<void> blocked;
static thread_local bool worker;
static thread_local int depth;
static SemaphoreHandle_t xSemaphoreCreateRecursiveMutexStatic(SemaphoreHandle_t m) { return m; }
static void vSemaphoreDelete(SemaphoreHandle_t) { assert(!depth); }
static void xSemaphoreTakeRecursive(SemaphoreHandle_t m, int wait) {
  assert(wait == portMAX_DELAY);
  if (worker && !depth) {
    assert(!m->try_lock());
    blocked.set_value();
  }
  m->lock();
  ++depth;
  events += worker ? "W" : "L";
}
static void xSemaphoreGiveRecursive(SemaphoreHandle_t m) {
  assert(depth > 0);
  events += worker ? "w" : "l";
  --depth;
  m->unlock();
}

static bool refuse;
template <class T>
std::unique_ptr<T> makeUniqueNoThrow(size_t n) {
  if (refuse) return nullptr;
  return std::make_unique<T>(n);
}
struct OtaUpdater {
  std::string getLatestVersion() const { return "9.9.9"; }
};
struct MappedInputManager {
  struct Labels;
};
namespace freeink::ui {
struct ListItem {
  const char *label, *subtitle, *value;
};
}  // namespace freeink::ui
struct Source {
  void* owner;
};
struct GfxRenderer {
  Source* shown = nullptr;
  Source* presentationSource() { return shown; }
  void forgetPresentation(Source* p) {
    assert(shown == p);
    events += "F";
    shown = nullptr;
  }
} renderer;

#include "canvas.inc"

extern "C" void setup(UpdateCanvas*);
extern "C" const char* label(UpdateCanvas*, uint32_t);
extern "C" void install(UpdateCanvas*);
extern "C" bool installed(UpdateCanvas*);
extern "C" void finish(UpdateCanvas*);
static bool empty(UpdateCanvas* c) { return !*label(c, 0x40000017); }

using Visit = bool (*)(UpdateCanvas*, void*, const XpUiBuffer*);
extern "C" bool xp_update_replay(UpdateCanvas*, Visit, void*, void*, bool);
static std::future<void> exitTask;
static Source replacement{&renderer};
static bool visit(UpdateCanvas* c, void* record, const XpUiBuffer* bank) {
  assert(depth == 1 && record == c->completed.record);
  assert(bank->commands == c->commands.get() && bank->command_capacity == 16 && !bank->hits && !bank->hit_capacity);
  assert(bank->commands[15].resource == 0x40000017);
  assert(!strcmp(label(c, 0x40000017), "Getting Public (2/3)"));
  events += "V";
  assert(!exitTask.valid());
  auto attempt = blocked.get_future();
  exitTask = std::async(std::launch::async, [c] {
    worker = true;
    xp_update_lock(c);
    assert(empty(c));  // unlend must precede the unlock
    install(c);
    xp_update_detach(c);
    events += "D";
    xp_update_unlock(c);
  });
  attempt.get();
  assert(c->commands && !installed(c));
  assert(!strcmp(label(c, bank->commands[15].resource), "Getting Public (2/3)"));
  renderer.shown = &replacement;
  return true;
}

int main() {
  MappedInputManager input;
  UpdateCanvas c("Fonts", renderer, input);
  setup(&c);
  c.completed = {};
  XpUiBuffer bank{};
  xp_update_lock(&c);
  assert(xp_update_reserve(&c, 16, &bank));
  bank.commands[15].resource = 0x40000017;
  refuse = true;
  assert(xp_update_reserve(&c, 8, &bank));
  assert(!xp_update_reserve(&c, 32, &bank));
  refuse = false;
  assert(!xp_update_reserve(&c, 129, &bank));
  assert(c.capacity == 16 && bank.commands == c.commands.get());
  auto* record = xp_update_loan(&c, &bank, false);
  assert(record && empty(&c));
  renderer.shown = &replacement;
  xp_update_unlock(&c);
  assert(!xp_update_replay(&c, visit, nullptr, nullptr, false));
  assert(events == "LlLl" && !depth && empty(&c));
  renderer.shown = static_cast<Source*>(record);
  auto refuseRows = [](UpdateCanvas* owner, void*, const XpUiBuffer*) {
    assert(depth == 1 && !empty(owner));
    return false;
  };
  assert(!xp_update_replay(&c, refuseRows, nullptr, nullptr, false));
  assert(!depth && empty(&c) && c.commands.get() == bank.commands);
  assert(xp_update_replay(&c, visit, nullptr, nullptr, false));
  exitTask.get();
  assert(events == "LlLlLlLVlWWwDw");
  assert(!c.commands && !c.capacity && installed(&c) && renderer.shown == &replacement);
  Source own{&c};
  renderer.shown = &own;
  xp_update_lock(&c);
  xp_update_detach(&c);
  xp_update_unlock(&c);
  assert(events == "LlLlLlLVlWWwDwLFl" && !renderer.shown);
  finish(&c);
}
