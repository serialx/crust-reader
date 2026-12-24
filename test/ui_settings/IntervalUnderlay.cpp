// Only the identities and branching of the production methods are under test.
// Pixel capture is a deterministic leaf and can fail after source admission.
#include <cassert>
#include <new>

namespace {
struct XpUiCommand {
  alignas(void*) int kind;
  int reserved[7];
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
#include "capture.inc"

bool capture(const PresentationSource* source) {
  DetachedRows rows;
  return RustActivityAdapter::captureDialogUnderlay(source, rows);
}
}  // namespace

int main() {
  XpUiCommand commands[5]{};
  XpPaintedList list{commands, 5};
  auto* receipt = new (commands + 3) Receipt{{nullptr, nullptr}, 3};
  auto* source = &receipt->source;
  assert(!capture(nullptr));
  assert(!capture(source));
  source->owner = &list;
  list.capacity--;
  assert(!capture(source));
  assert(captures == 0);
  list.capacity++;
  assert(capture(source));
  available = false;
  assert(!capture(source));
  assert(captures == 2);
}
