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
struct StartupLabels {
  const char* panic;
  static bool freeze(void* p, ListBandPresentation& f, const XpUiCommand& c, XpUiRect r) {
    return f.text(c, r, static_cast<const StartupLabels*>(p)->panic);
  }
};
#define LOG_INF(...)
constexpr int XP_UI_BOOT_HEADER = 90;
static struct Mapping {
  struct Labels {
    const char *btn1, *btn2, *btn3, *btn4;
  };
  Labels mapLabels(const char*, const char*, const char*, const char*) { return {"B", "S", "U", "D"}; }
} mappedInputManager;
static void drawReaderUtilityFooter(GfxRenderer&, Mapping&, XpUiRect clip, const XpAppText* labels) {
  assert(clip.x == 2 && labels[0].len == 4 && !labels[1].len);
  note(reinterpret_cast<const char*>(labels[0].data));
}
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
extern "C" SimpleBinding bind(void*, const char*);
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
  if (screen == XP_SIMPLE_CRASH) return prepareStartupBands(*scene, *paint, b);
  if (screen == XP_SIMPLE_QR) {
    deliverQr(b, *scene, paint->context);
    return nullptr;
  }
  assert(screen == XP_SIMPLE_MESSAGE);
  const auto& clear = scene->commands[0];
  const auto& c = scene->commands[1];
  assert(clear.kind == XP_UI_CLEAR && clear.paint == 1 && clear.rect.w == 480 && clear.rect.h == 800);
  assert(c.style == 5 && c.rect.x == -3 && c.rect.y == 88 && c.font == 17);
  deliverMessage(b, *scene, paint->context);
  return nullptr;
}

static void visit(void* p, PresentationRows&) { ++*static_cast<int*>(p); }
extern "C" SimpleBinding bind_qr(void*, const XpUiCommand*, XpAppText);
static void checkQr() {
  int calls = 0;
  {
    XpUiCommand commands[4]{};
    commands[0].kind = XP_UI_CLEAR;
    for (int i = 1; i < 4; ++i) {
      commands[i].kind = XP_UI_BITMAP;
      commands[i].generation = 1;
    }
    commands[1].resource = 1000;
    commands[2].resource = 1004;
    commands[3].resource = 1001;
    uint8_t data[] = {'X', 'Y'};
    struct {
      ListBandPresentation::Receipt receipt;
      uint64_t tail[3];
    } slot{};
    auto b = bind_qr(&slot, commands, {data, 1});
    auto& r = slot.receipt;
    r.commands = 4;
    r.source = {b.slot, b.replay};
    assert(!r.source.withPresentationRows(visit, &calls));
    renderer.current = &r.source;
    assert(!r.source.replay(b.slot, nullptr, nullptr, nullptr, false));
    assert(!r.source.replay(b.slot, visit, &calls, &output, false));
    r.commands = 3;
    assert(!r.source.captureDetachedRows(output));
    r.commands = 4;
    commands[2].resource = 1003;
    assert(!r.source.captureDetachedRows(output));
    commands[2].resource = 1004;
    commands[3].generation = 2;
    assert(!r.source.captureDetachedRows(output));
    commands[3].generation = 1;
    scenario = "encode";
    assert(!r.source.captureDetachedRows(output) && !output);
    scenario = "digest";
    assert(!r.source.withPresentationRows(visit, &calls) && calls == 0);
    scenario.clear();
    for (deny = 1; deny <= 8; ++deny) {
      attempts = 0;
      assert(!r.source.captureDetachedRows(output, true) && !output && attempts == deny);
    }
    deny = 0;
    assert(r.source.withPresentationRows(visit, &calls) && calls == 1);
    assert(r.source.captureDetachedRows(output) && output.canReleasePixels());
    assert(output.releasePixels());
    scenario = "digest";
    assert(!output.prepare() && !output);
    scenario.clear();
    assert(r.source.captureDetachedRows(output, true));
    renderer.current = nullptr;
    data[0] = 'Z';
    commands[1].resource = 0;
  }
  seen.clear();
  assert(*output.band(7, 1) == 73 && output.prepare() && seen.empty());
  assert(output.releasePixels() && output.prepare() && *output.band(7, 1) == 73);
  for (auto* label : {"Title", "qr", "Back"}) assert(std::count(seen.begin(), seen.end(), label) == 1);
  output.reset();
}

int main() {
  checkTransfer();
  checkMenu();
  checkQr();
  int calls = 0;
  StartupBands* startup;
  CrashRecord slot{};
  {
    XpUiCommand commands[2]{};
    commands[0].kind = XP_UI_CLEAR;
    commands[1].kind = XP_UI_TEXT_HANDLE;
    commands[1].resource = commands[1].generation = 1;
    XpUiScene scene{commands, nullptr, nullptr, 1, 2};
    StartupLabels labels{"panic"};
    XpUiPaint paint{&labels, nullptr, nullptr,
                    [](void*, uint32_t id, uint32_t gen) -> uint8_t { return id == 1 && gen == 1; }};
    auto b = bind(&slot, nullptr);
    startup = static_cast<StartupBands*>(prepareStartupBands(scene, paint, b));
    assert(startup && !renderer.current && startup->next.receipt.source.owner == &slot);
    finishCrash(startup);
  }
  auto& crash = slot.receipt.source;
  assert(renderer.current == &crash && crash.owner == &slot);
  seen.clear();
  assert(crash.withPresentationRows(visit, &calls) && calls == 1 && std::count(seen.begin(), seen.end(), "panic") == 1);
  assert(!crash.replay(&slot, nullptr, nullptr, nullptr, false));
  assert(!crash.replay(&slot, visit, &calls, &output, false));
  slot.receipt.commands = 3;
  assert(!crash.withPresentationRows(visit, &calls));
  renderer.current = nullptr;
  slot.receipt.commands = 2;
  assert(!crash.withPresentationRows(visit, &calls) && calls == 1);
  {
    char label[] = "#borrowed";
    struct {
      ListBandPresentation::Receipt receipt;
      uint64_t tail[2];
    } message{};
    auto b = bind(&message, label);
    auto& r = message.receipt;
    r.source = {b.slot, b.replay};
    r.commands = 2;
    r.popups[0] = {{"one"}, -1, ListBandPresentation::Popup::Kind::Message};
    r.popups[1] = {{"two"}, 99, ListBandPresentation::Popup::Kind::Message};
    assert(!r.source.captureDetachedRows(output, true));
    renderer.current = &r.source;
    assert(r.source.withPresentationRows(visit, &calls) && calls == 2);
    scenario = "digest";
    assert(!r.source.withPresentationRows(visit, &calls) && calls == 2);
    scenario.clear();
    for (deny = 1; deny <= 5; ++deny) {
      attempts = 0;
      assert(!r.source.captureDetachedRows(output, true) && !output && attempts == deny);
    }
    deny = 0;
    assert(r.source.captureDetachedRows(output, true) && output.canReleasePixels());
    output.releasePixels();
    strcpy(label, "#expired");
    renderer.current = nullptr;
  }
  seen.clear();
  assert(output.prepare() && *output.band(7, 1) == 73);
  for (auto* label : {"borrowed", "one", "two"}) assert(std::count(seen.begin(), seen.end(), label) == 1);
  output.reset();
}
