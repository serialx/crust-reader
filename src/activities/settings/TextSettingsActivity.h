#pragma once
#include <xp_ui_text_settings.h>

#include <atomic>

#include "ReaderFontSizes.h"
#include "activities/Activity.h"

class TextSettingsActivity final : public Activity {
 public:
  enum class Tab : uint8_t { Family, Size, Layout, Style, Count };
  TextSettingsActivity(GfxRenderer&, MappedInputManager&, const ReaderFontCatalog*, Tab initialTab = Tab::Family);
  void onEnter() override;
  void onExit() override;
  void loop() override;
  void render(RenderLock&&) override;

 private:
  // A pending render can observe the published activity before onEnter.
  std::atomic<XpTextOwner*> live{nullptr};
  XpTextOwner owner{};
  Tab tab;
};

namespace textsettings {
void storage(GfxRenderer&, MappedInputManager&, uint8_t operation, void* storage, void* data);
}
