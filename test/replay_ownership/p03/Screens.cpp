#include <xp_simple_screen.h>

#include <vector>

#include "fixture.inc"
static std::vector<std::string> seen;
extern "C" void note(const char* s, int) { seen.emplace_back(s); }

struct SimpleBands {
  ListBandPresentation frame;
  int headerId = 0;
  SimpleBands(GfxRenderer& r, const XpUiScene& s, XpUiPaint) : frame(r, s) {}
};
static struct Mapping {
  struct Labels {
    const char *btn1, *btn2, *btn3, *btn4;
  };
  Labels mapLabels(const char*, const char*, const char*, const char*) { return {"B", "S", "U", "D"}; }
} mappedInputManager;
namespace QrUtils {
// Exercise the production module allocation and freeze with a one-byte encoder double.
static size_t xp_assets_qr_plan(const uint8_t* data, size_t n, uint8_t* version, size_t* length) {
  assert(n == 1 && data[0] == 'X' && !data[1]);
  *version = 1;
  *length = n;
  return 56;
}
static bool encode() { return scenario != "encode"; }
static bool xp_assets_qr_bitmap(const uint8_t* data, size_t n, uint8_t* bits, size_t bytes, uint8_t* modules, void*,
                                bool (*encoder)()) {
  assert(data[0] == 'X' && n == 1 && bytes == 56);
  *modules = 21;
  bits[0] = 3;
  bits[55] = 9;
  return encoder();
}
#include "qr.inc"
}  // namespace QrUtils
#include "simple.inc"
static_assert(sizeof(ListBandPresentation::Receipt) == 72);
#include "Menu.h"
#include "Transfer.h"
extern "C" void* xp_native_simple_band_prepare(XpSimpleScreen screen, const void*, size_t, const XpUiScene* scene,
                                               const XpUiPaint* paint, void* p) {
  auto& b = *static_cast<SimpleBinding*>(p);
  assert(b.delivery);
  if (screen == XP_SIMPLE_TRANSFER) {
    auto& rows = *b.delivery;
    rows.delivered = deliverTransfer(b.slot, *scene, paint->context, rows.visit, rows.context, rows.out, rows.repeat);
    return nullptr;
  }
  if (screen == XP_SIMPLE_SETTINGS_ROOT || screen == XP_SIMPLE_NETWORK_MODES) {
    auto& rows = *b.delivery;
    assert((screen == XP_SIMPLE_NETWORK_MODES) == (static_cast<MenuRows*>(paint->context)->network != nullptr));
    rows.delivered = deliverMenu(b.slot, *scene, paint->context, rows.visit, rows.context, rows.out, rows.repeat);
    return nullptr;
  }
  abort();
}

static void visit(void* p, PresentationRows&) { ++*static_cast<int*>(p); }

int main() {
  checkTransfer();
  checkMenu();
}
