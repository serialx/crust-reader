#include "boot.h"
#define XP_BUTTON_HINTS firmwareHints
#include "activities/RustAppResources.cpp"
#undef XP_BUTTON_HINTS

extern "C" const XpButtonHints XP_BUTTON_HINTS{
    [](const void* r, XpButtonHintFacts* out) {
      call("hints.sample");
      firmwareHints.sample(r, out);
    },
};
