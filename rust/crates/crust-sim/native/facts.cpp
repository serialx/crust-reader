// Keep the firmware table and wrap each observed callback at its declared ABI.
#include "boot.h"
#define XP_APP_TEXT_FACTS firmwareText
#include "RustUiRenderer.cpp"
#undef XP_APP_TEXT_FACTS

extern "C" const AppTextFacts XP_APP_TEXT_FACTS{
    [](const GfxRenderer*) { unserved("text.beginClear"); },
    [](const GfxRenderer* r) {
      call("text.plan");
      return firmwareText.plan(r);
    },
    [](const uint8_t* p) {
      call("text.flash");
      return firmwareText.flash(p);
    },
};
