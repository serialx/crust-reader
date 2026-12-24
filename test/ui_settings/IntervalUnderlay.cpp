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
struct RustActivityAdapter {
  static bool captureDialogUnderlay(const PresentationSource*, DetachedRows&);
};

bool available = true;
unsigned captures = 0;
const PresentationSource* recorded = nullptr;
}  // namespace
// Rust admits a recorded list and copies it. replay_ownership/p35 runs the shipping one.
extern "C" bool xp_recorded_list_capture(const PresentationSource* source, DetachedRows*) {
  if (!source || source != recorded) return false;
  ++captures;
  return available;
}
namespace {
#include "capture.inc"

bool capture(const PresentationSource* source) {
  DetachedRows rows;
  return RustActivityAdapter::captureDialogUnderlay(source, rows);
}
}  // namespace

int main() {
  const PresentationSource list{};
  const auto* source = &list;
  assert(!capture(nullptr));
  assert(!capture(source));
  assert(captures == 0);
  recorded = source;
  assert(capture(source));
  available = false;
  assert(!capture(source));
  assert(captures == 2);
}
