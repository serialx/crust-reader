struct ActivityResultHandler {};
struct ActivityResult {};
// clang-format off
#include "Activity.h"
#include "Activity.cpp"
// clang-format on

XpUiInput snapshot{};
XpUiInput rustInputSnapshot(MappedInputManager&) {
  trace("sample", snapshot.released, snapshot.held, snapshot.touch_flags);
  return snapshot;
}
int32_t xp_native_width(const XpNativeProvider*, int32_t, const uint8_t*, size_t, uint8_t, int32_t) { return 0; }
uint8_t xp_ui_input_due(const XpUiInterest*, const XpUiInput*) {
  trace("due");
  return 1;
}
uint8_t xp_ui_hit(const XpUiScene* scene, int16_t, int16_t, uint16_t, XpUiInteraction* out) {
  trace("hit", scene->command_count, scene->text_len, scene->commands != nullptr);
  out->action = 42;
  return 1;
}
namespace haptic_feedback {
void touchAction(bool value) { trace("haptic", value); }
}  // namespace haptic_feedback
// clang-format off
#include "RustActivityAdapter.h"
#include "RustActivityAdapter.cpp"
// clang-format on

struct Screen final : RustActivityAdapter {
  Publication published;
  Screen() : RustActivityAdapter("probe", ::renderer, mappedInputManager) {}
  Publication* rustPublication() override { return &published; }
  bool buildRustScene(XpUiScene& scene) override {
    trace("build", scenario.build);
    static XpUiCommand command{};
    scene.commands = &command;
    scene.command_count = 1;
    scene.text_len = 3;
    scene.refresh = XP_UI_FAST;
    return scenario.build;
  }
  bool rustSceneCurrent() const override {
    trace("current", scenario.current);
    return scenario.current;
  }
  void rustPublished() override { trace("published"); }
  void rustSceneFailed() override { trace("failed"); }
  XpUiEffect updateRust(const XpUiInput& input) override {
    trace("model.update", input.action);
    XpUiEffect effect{};
    effect.invalidate = 1;
    effect.kind = XP_UI_ACTIVATE;
    return effect;
  }
  void applyRustEffect(const XpUiEffect& effect) override { trace("effect", effect.kind); }
  void paint() {
    task = Render;
    render(RenderLock{});
    trace("gate", sceneGate().failed, published.ready, sceneGate().suppressed_buttons);
    task = Loop;
  }
};

// copyCover uses separate paths for the replacement and cleanup. Keep their
// identity, open/close order and content checksums observable without disk I/O.
namespace cover {
enum Failure { None, Replace, Short, Read, Source, Temp, Allocate };
Failure failure;
constexpr const char* source = "in";
constexpr const char* temp = "tmp";
constexpr const char* dest = "out";
int pathId(const char* p) { return p == source ? 1 : p == temp ? 2 : p == dest ? 3 : 0; }
int target, partial;
struct HalFile {
  int id = 0, reads = 0;
  int read(uint8_t* p, size_t n) {
    int size = reads++ == 0 ? int(n) : failure == Read ? -1 : reads == 2 ? 3 : 0;
    if (size > 0) memset(p, reads, size);
    trace("copy.read", id, n, size);
    return size;
  }
  size_t write(const uint8_t* p, size_t n) {
    size_t count = n - (failure == Short);
    trace("copy.write", id, count, digest(p, count));
    partial += count;
    return count;
  }
  size_t size() const { std::abort(); }
  bool close() {
    trace("copy.close", id);
    id = 0;
    return true;
  }
  ~HalFile() {
    if (id) close();
  }
};
struct {
  bool openFileForRead(const char*, const char* p, HalFile& file) {
    trace("copy.source", pathId(p));
    if (failure == Source) return false;
    file.id = pathId(p);
    return true;
  }
  bool openFileForWrite(const char*, const char* p, HalFile& file) {
    trace("copy.temp", pathId(p));
    if (failure == Temp) return false;
    file.id = pathId(p);
    return true;
  }
  bool replaceFile(const char* from, const char* to) {
    trace("copy.replace", pathId(from), pathId(to), failure != Replace);
    if (failure == Replace) return false;
    target = partial;
    partial = 0;
    return true;
  }
  bool exists(const char*) { std::abort(); }
  bool remove(const char* p) {
    trace("copy.remove", pathId(p));
    if (p == temp) partial = 0;
    return true;
  }
} Storage;
template <class T>
std::unique_ptr<T> makeUniqueNoThrow(size_t n) {
  trace("copy.allocate", n);
  return failure == Allocate ? nullptr : std::make_unique<T>(n);
}
#include "copy.inc"
void cases() {
  for (auto fail : {Replace, None, Short, Read, Source, Temp, Allocate}) {
    start("replacement", fail);
    failure = fail;
    target = 77;
    partial = 0;
    bool shortage = false;
    bool ok = copyCover(source, dest, temp, &shortage);
    trace("copy.result", ok, shortage);
    trace("copy.files", target, partial);
  }
}
}  // namespace cover

extern "C" void navigation(uint8_t);
constexpr uint8_t REMOTE_IDLE = 6;

void reentryCases() {
  for (int id = 0; id < REMOTE_IDLE; ++id) {
    start("navigation", id);
    navigation(id);
  }
  start("ownership");
  hooks->model_lock();
  hooks->model_unlock();
  navigation(REMOTE_IDLE);
  {
    RenderLock lock;
    trace("self", RenderLock::heldByCaller(), RenderLock::peek(), hooks->render_owned_by_current_task_retire_p18());
    forbiddenWait(Loop);
    task = Other;
    trace("other", RenderLock::heldByCaller(), RenderLock::peek(), hooks->render_owned_by_current_task_retire_p18());
    navigation(REMOTE_IDLE);
    RenderLock busy(RenderLock::Mode::Try);
    trace("busy", busy.ownsLock());
    task = Loop;
    lock.unlock();
  }
  forbiddenWait(Render);
  start("waiter");
  scenario.themeWait = 2;
  scenario.secondWaiter = true;
  hooks->notify_render();
  activityManager.requestUpdateAndWait();
  scenario.secondWaiter = false;
  activityManager.requestUpdateAndWait();
  hooks->notify_render();
  runRender();

  for (int id = 0; id < 5; ++id) {
    start("adapter", id);
    Screen screen;
    scenario = {};
    screen.paint();
    scenario.current = id != 1;
    scenario.paint = id != 2;
    scenario.build = id != 3;
    scenario.band = id == 4;
    screen.paint();
    snapshot = {};
    snapshot.released = XP_UI_BACK;
    screen.loop();
    snapshot = {};
    snapshot.pressed = snapshot.held = XP_UI_CONFIRM;
    snapshot.touch_flags = XP_UI_TOUCH_PRESSED;
    screen.loop();
    screen.loop();
    scenario = {};
    screen.paint();
    snapshot = {};
    snapshot.released = XP_UI_CONFIRM;
    snapshot.touch_flags = XP_UI_TOUCH_RELEASED;
    screen.loop();
    screen.loop();
  }
  cover::cases();
}
