#include <xp_dialog.h>

#include <cassert>
#include <cstdio>
#include <cstring>
#include <memory>
#include <string>
#include <utility>

struct GfxRenderer {
} renderer;
struct MappedInputManager {
} mappedInputManager;
enum Id { STR_CANCEL, STR_CONFIRM, STR_BACK, STR_SELECT, STR_DIR_UP, STR_DIR_DOWN };
const char* tr(Id id) {
  const char* labels[] = {"cancel", "ok", "back", "select", "up", "down"};
  return labels[id];
}
static int failure;
static std::string trace;
static void drawReaderUtilityFooter(GfxRenderer&, const MappedInputManager&, XpUiRect, const XpAppText* labels) {
  for (int i = 0; i < 4; ++i) trace.append(reinterpret_cast<const char*>(labels[i].data), labels[i].len);
}
static void sampleUtilityFacts(GfxRenderer&, const MappedInputManager&, XpUiUtilityFacts&) {}
static bool xp_app_confirmation_view(uint8_t, const XpUiUtilityFacts*, const char* const*, const XpUiBuffer* buffer,
                                     XpUiScene*) {
  assert(buffer->command_capacity == 10 && buffer->hit_capacity == 3);
  return true;
}
struct ListBandPresentation {
  ListBandPresentation(GfxRenderer&, const XpUiScene&) {}
  bool text(const XpUiCommand&, XpUiRect, const char* label) {
    trace += label;
    return failure != 2;
  }
  bool stamp(auto paint, void* data, const XpUiCommand& command, XpUiRect clip) {
    paint(data, nullptr, &command, clip);
    return failure != 3;
  }
  bool prepare(const XpUiPaint& bindings, auto freeze) {
    assert(!bindings.resource_valid(bindings.context, 1, 2));
    assert(!bindings.resource_valid(bindings.context, 5, 1));
    for (unsigned handle : {1, 2, 3, 4, 1001}) {
      XpUiCommand c{};
      c.resource = handle;
      assert(bindings.resource_valid(bindings.context, handle, 1));
      if (!freeze(bindings.context, *this, c, {})) return false;
    }
    return true;
  }
};
template <typename T, typename... Args>
auto makeUniqueNoThrow(Args&&... args) {
  if (failure == 1 && std::is_same_v<T, ListBandPresentation>) return std::unique_ptr<T>{};
  return std::make_unique<T>(std::forward<Args>(args)...);
}
// LEGACY
// NATIVE
int main() {
  XpUiScene scene{};
  for (int n = 0; n < 128; ++n) {
    std::string title(n, 'A'), body(127 - n, 'b');
    const char* labels[] = {title.c_str(), body.c_str(), tr(STR_CANCEL), tr(STR_CONFIRM)};
    for (failure = 0; failure < 4; ++failure) {
      trace.clear();
      const auto old = prepareConfirmationFrame(renderer, mappedInputManager, labels[0], labels[1], n % 2);
      const auto expected = std::exchange(trace, {});
      std::unique_ptr<ListBandPresentation> live(
          static_cast<ListBandPresentation*>(xp_confirmation_freeze(&scene, labels)));
      assert(bool(live) == bool(old) && expected == trace);
      if (live) {
        const char* mutant[] = {labels[0], labels[1], labels[3], labels[2]};
        trace.clear();
        delete static_cast<ListBandPresentation*>(xp_confirmation_freeze(&scene, mutant));
        assert(trace != expected);
      }
    }
  }
  puts("512 confirmation recordings matched");
}
