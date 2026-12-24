#include <GfxRenderer.h>

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <xp_ui.h>

extern GfxRenderer renderer;

// A record behind the painted commands of a screen ends with them.
extern "C" void xp_native_menu_forget(const XpUiCommand* commands, size_t count) {
  const auto* source = renderer.presentationSource();
  const auto address = reinterpret_cast<uintptr_t>(source);
  const auto base = reinterpret_cast<uintptr_t>(commands);
  if (source && commands && address >= base && address - base < count * sizeof(*commands)) {
    renderer.forgetPresentation(source);
  }
}
#endif
