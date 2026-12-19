// Only the identities and branching of the production methods are under test.
// Pixel capture is a deterministic leaf and can fail after source admission.
#include <cassert>
#include <new>

namespace {
enum { XP_UI_CLEAR, XP_UI_FILL };
struct XpUiCommand {
  int kind;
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
struct RecordedList {
  Receipt receipt;
  const XpUiCommand* commands;
  bool describe;
  bool valid;
};
bool validRecord(const RecordedList& record) { return record.valid; }
constexpr int renderer = 42;
struct RustActivityAdapter {
  static void replayRecordedList() {}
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
  RustActivityAdapter owner;
  XpUiCommand commands[3]{};
  RecordedList list{{{&owner, nullptr}, 3}, commands, true, true};
  auto* source = &list.receipt.source;
  assert(!record(nullptr));
  assert(!record(source));
  source->replay = RustActivityAdapter::replayRecordedList;
  list.describe = false;
  assert(!record(source));
  assert(captures == 0);

  list.describe = true;
  list.valid = false;
  assert(!record(source));
  assert(captures == 0);
  list.valid = true;
  assert(record(source));
  DetachedRows repeat;
  assert(DialogPresentation::captureParent(false, source, repeat, true));
  available = false;
  assert(!record(source));
  assert(!DialogPresentation::captureParent(false, source, repeat, true));
  assert(record(nullptr, XP_UI_CLEAR));
  assert(captures == 4);
}
