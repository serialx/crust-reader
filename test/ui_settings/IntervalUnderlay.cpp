// Only the identities and branching of the production methods are under test.
// Pixel capture is a deterministic leaf and can fail after source admission.
#include <cassert>
#include <new>

namespace {
enum { XP_UI_CLEAR, XP_UI_FILL };
struct XpUiCommand {
  alignas(void*) int kind;
  int reserved[7];
};
struct XpUiScene {
  const XpUiCommand* commands;
  unsigned command_count;
};
struct XpUiUtilityLayout {
  void* buffer[32];
};
struct DetachedRows {};
struct PresentationSource {
  void* owner;
  void (*replay)();
};
struct Receipt {
  PresentationSource source;
  unsigned commands;
};
struct ListBandPresentation {
  using Receipt = ::Receipt;
};
struct XpPaintedList {
  const XpUiCommand* commands;
  unsigned capacity;
};
constexpr unsigned slots = 2;
constexpr bool describePaintedRow = true;
constexpr int renderer = 42;
struct RustActivityAdapter {
  static bool captureDialogUnderlay(const PresentationSource*, DetachedRows&);
};

bool available = true;
unsigned captures = 0;
bool captureSuspendedList(int renderer, const XpUiCommand* commands, const Receipt& receipt, bool describe,
                          DetachedRows&) {
  assert(renderer == 42 && commands && receipt.commands == 3 && describe);
  ++captures;
  return available;
}
bool captureRestoredPercentPage(const void*, DetachedRows&, bool) {
  assert(false);
  return false;
}

#include "capture.inc"

struct SimpleBands {
  struct Frame {
    bool installed = false;
    bool floating = false;
    void record(const Receipt&) { installed = true; }
    void useDetachedUnderlay(DetachedRows&) { floating = true; }
  } frame;
  DetachedRows underlay;
  const char* name = nullptr;
};
struct DialogFrame {
  void* layout;
  const void* parent;
  const void* owner;
  const char* label;
};
struct DialogPresentation {
  Receipt receipt;
  const XpUiCommand* commands;
  const void* parent;
  const void* owner;
  const char* label;
  bool reader;
  static void replay() {}
#include "dialog.inc"
};

bool record(const PresentationSource* source, int kind = XP_UI_FILL) {
  SimpleBands bands;
  XpUiCommand first{kind};
  alignas(DialogPresentation) unsigned char storage[sizeof(XpUiUtilityLayout)];
  const bool ok = DialogPresentation::record(bands, {&first, 1}, {storage, source, nullptr, nullptr}, false);
  assert(bands.frame.installed == ok);
  assert(bands.frame.floating == (ok && kind != XP_UI_CLEAR));
  return ok;
}
}  // namespace

int main() {
  XpUiCommand commands[5]{};
  XpPaintedList list{commands, 5};
  auto* receipt = new (commands + 3) Receipt{{nullptr, nullptr}, 3};
  auto* source = &receipt->source;
  assert(!record(nullptr));
  assert(!record(source));
  source->owner = &list;
  list.capacity--;
  assert(!record(source));
  assert(captures == 0);
  list.capacity++;
  assert(record(source));
  DetachedRows repeat;
  assert(DialogPresentation::captureParent(false, source, repeat, true));
  available = false;
  assert(!record(source));
  assert(!DialogPresentation::captureParent(false, source, repeat, true));
  assert(record(nullptr, XP_UI_CLEAR));
  assert(captures == 4);
}
