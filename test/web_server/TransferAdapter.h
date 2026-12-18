#pragma once

using StaticSemaphore_t = std::mutex;
using SemaphoreHandle_t = std::mutex*;
constexpr int portMAX_DELAY = 0;
SemaphoreHandle_t xSemaphoreCreateMutexStatic(StaticSemaphore_t* storage) { return storage; }
void xSemaphoreTake(SemaphoreHandle_t mutex, int) { mutex->lock(); }
void xSemaphoreGive(SemaphoreHandle_t mutex) { mutex->unlock(); }

struct RustActivityAdapter : Activity {
  RustActivityAdapter(const char*, GfxRenderer&, MappedInputManager&) {}
  struct ModelLock {
    explicit ModelLock(Activity&) {}
  };
  virtual void onEnter() {}
  virtual void onExit() {}
  virtual void loop() {}
  virtual void render(RenderLock&&) {}
  virtual bool skipLoopDelay() = 0;
  virtual bool preventAutoSleep() = 0;
  virtual bool buildRustScene(XpUiScene&) = 0;
  virtual bool rustSceneCurrent() const = 0;
  virtual XpUiPaint rustResources() = 0;
};
