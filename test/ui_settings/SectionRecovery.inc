// Exercise the frozen native section's scene builder and the real adapter failure/retry path.
#include <semaphore>

#include "activities/settings/SettingsRowsLock.h"

struct SettingsActivity : SettingsUiActivity {
  using SettingsUiActivity::SettingsUiActivity;
  SettingsRowsLock::State rowsState;
  bool rowsNeedRebuild = false;
  unsigned rebuilt = 0;
  void rebuildRowItems() { ++rebuilt; }
  bool buildRustScene(XpUiScene& scene) override;
};

static void checkSectionRecovery() {
  enum class Fault { InitialArena, ArenaGrowth, BufferedPaint };
  for (const auto fault : {Fault::InitialArena, Fault::ArenaGrowth, Fault::BufferedPaint}) {
    GfxRenderer renderer;
    MappedInputManager input;
    SettingsActivity section("settings", renderer, input);
    xp_ui_settings_list_init(&section.state, 0);
    section.commandCapacity = 48;
    const unsigned request = fault == Fault::ArenaGrowth ? 64 : 48;
    renderer.paintOk = fault != Fault::BufferedPaint;

    std::binary_semaphore start{0}, waiting{0}, completed{0};
    std::atomic<bool> edited{false};
    std::thread editor([&] {
      start.acquire();
      // The allocator must see this input claim before returning the injected result.
      thread_local static std::binary_semaphore* signal;
      signal = &waiting;
      onTaskDelay = [] {
        onTaskDelay = nullptr;
        signal->release();
      };
      SettingsRowsLock rows(section.rowsState, SettingsRowsLock::Owner::Input);
      section.rowsNeedRebuild = true;
      edited = true;
      completed.release();
    });
    arenaFault = [&](unsigned n) {
      if (n != request) return false;
      start.release();
      assert(waiting.try_acquire_for(std::chrono::seconds(3)));
      assert(!edited);
      return fault != Fault::BufferedPaint;
    };
    section.render(RenderLock{});
    assert(section.rejected() && section.failures == 1 && !section.publication.ready);
    assert(completed.try_acquire_for(std::chrono::seconds(3)));
    editor.join();
    assert(edited);

    arenaFault = {};
    renderer.paintOk = true;
    section.render(RenderLock{});
    assert(section.rebuilt == 1 && section.commandCapacity == 64);
    assert(section.publication.ready && !section.rejected() && section.failures == 1);
  }
}
