// Every reader client in turn becomes the source of the screen, lends its page and leaves.
#include <PresentationSource.h>
#undef NDEBUG
#include <cassert>
#include <cstdio>
#include <random>
#include <vector>

struct X3BandTransfer {
  XpDisplaySource* source;
};
struct Bus {
  X3BandTransfer* transfer = nullptr;
  bool hasResidentSource() const { return transfer; }
};
struct RustPanelDriver {
  static inline int finished = 0, cleaned = 0;
  static void swapIdleResidentSource(Bus& bus, X3BandTransfer*& standby) { std::swap(bus.transfer, standby); }
  void displayFinish(Bus& bus, const uint8_t*) {
    assert(bus.transfer);
    ++finished;
  }
  void cleanupGrayscaleBuffers(Bus&, const uint8_t*) { ++cleaned; }
  void clearResidentTextSource(Bus& bus) { bus.transfer = nullptr; }
};
namespace BoardConfig {
bool usesDetectedBandPath() { return true; }
}  // namespace BoardConfig

namespace freeink {
class FreeInkDisplay {
 public:
#include "baseline.h.inc"
  void finishResidentBaseline(bool cleanup, XpDisplaySource* replacement = nullptr);
  void swapIdleResidentSource(X3BandTransfer*& standby) { RustPanelDriver::swapIdleResidentSource(_bus, standby); }
  // One windowed refresh that leaves the old rows to write, as the toolbar submits it.
  void submit(X3BandTransfer* transfer) {
    _bus.transfer = transfer;
    _refreshPending = true;
    _pendingSingleBufferFrame = frameBuffer;
  }

 private:
  enum class PanelSel { X3 } _panelSel = PanelSel::X3;
  RustPanelDriver panel;
  RustPanelDriver* _driver = &panel;
  Bus _bus;
  uint8_t frameBuffer[1]{};
  bool _refreshPending = false, _baselineFromSource = false;
  union {
    const uint8_t* _pendingSingleBufferFrame = nullptr;
    DeferredBaseline* _pendingBaseline;
  };
};
}  // namespace freeink
using namespace freeink;
#include "baseline.cpp.inc"

struct HalDisplay : FreeInkDisplay {
} display;
class GfxRenderer {
 public:
#include "publication.inc"
 private:
  mutable const PresentationSource* lastSource = nullptr;
  mutable PresentationSource directSource{};
  mutable OwnedPresentation* navigationOrigin_ = nullptr;
} renderer;
#include "leaves.inc"

static int seen;
template <int id>
static bool lend(void* owner, PresentationSource::Use, void*, DetachedRows*, bool) {
  assert(owner || id == 5);
  seen = id;
  return true;
}
// Direct clients publish their owner. The list and the toolbar publish a receipt that they keep.
enum Kind { Book, Xtc, Viewer, Dictionary, Footnote, White, List, Toolbar, Kinds };
static constexpr PresentationSource::Replay replays[] = {lend<0>, lend<1>, lend<2>, lend<3>,
                                                         lend<4>, lend<5>, lend<6>, lend<7>};
static PresentationSource white{nullptr, replays[White]};
struct Client {
  Kind kind;
  PresentationSource receipt;
  explicit Client(Kind kind) : kind(kind), receipt{this, replays[kind]} {}
  bool direct() const { return kind < White; }
  void show() {
    if (direct())
      xp_native_replay_publish(this, replays[kind]);
    else
      xp_native_source_publish(kind == White ? &white : &receipt);
  }
  bool shown() const {
    const auto* now = xp_native_recorded_source();
    if (!now || now->replay != replays[kind]) return false;
    return kind == White ? now == &white : direct() ? now->owner == this : now == &receipt;
  }
  // A direct client forgets its owner. A receipt goes with its arena, so its screen clears the source first.
  void leave() {
    if (direct())
      xp_native_source_forget(this);
    else if (kind != White && shown())
      xp_native_source_publish(nullptr);
  }
};
// A popup above any client. It holds a direct source by address, as app/scene/overlay.rs does.
struct Popup final : OwnedPresentation {
  static inline int live = 0;
  explicit Popup(const PresentationSource* parent) : OwnedPresentation(LAYER, parent) { ++live; }
  ~Popup() { --live; }
  static bool rows(OwnedPresentation* self, Use use, void* context, DetachedRows* out, bool repeat) {
    const auto* root = self->root();
    return root && root->replay(root->owner, use, context, out, repeat);
  }
  static constexpr Operations LAYER{rows, destroy<Popup>};
};
static void cover() {
  auto* popup = new Popup(xp_native_recorded_source());
  xp_native_source_publish(popup);
  popup->release();
}
static void expect(const Client* client) {
  const auto* now = xp_native_recorded_source();
  assert(!client == !now);
  if (!client) return;
  assert(client->shown() && xp_native_simple_current(const_cast<PresentationSource*>(now)));
  assert(!xp_native_simple_current(const_cast<Client*>(client)));
  seen = -1;
  assert(xp_native_sleep_displayed()->withPresentationRows(nullptr, nullptr) && seen == client->kind);
}

static void owners() {
  Client book(Book), other(Book);
  xp_native_source_forget(&book);  // Nothing was shown.
  xp_native_source_forget(nullptr);
  expect(nullptr);
  book.show();
  xp_native_source_forget(&other);
  xp_native_source_forget(nullptr);
  expect(&book);
  // An exit below a popup clears the root and drops the popup.
  cover();
  expect(&book);
  assert(xp_native_sleep_displayed() != xp_native_recorded_source() && Popup::live == 1);
  xp_native_source_forget(&other);
  expect(&book);
  xp_native_source_forget(&book);
  expect(nullptr);
  assert(!Popup::live && !xp_native_sleep_displayed());
  // The late exit of an owner that another screen replaced changes nothing.
  other.show();
  xp_native_source_forget(&book);
  expect(&other);
  Client list(List);
  list.show();
  other.leave();
  expect(&list);
  // The end of a sleep loan keeps the record but drops its owner, so a late exit cannot find it.
  other.show();
  xp_native_sleep_unpublish(&other);
  assert(xp_native_recorded_source() && !xp_native_recorded_source()->owner);
  xp_native_source_forget(&other);
  assert(xp_native_recorded_source());
  xp_native_source_publish(nullptr);
  expect(nullptr);
}

// Book, XTC, viewer, dictionary and back to the lists, each with a page turn, a popup and an exit.
static void tour() {
  for (bool popup : {false, true})
    for (bool exitFirst : {false, true}) {
      std::vector<Client> clients;
      for (Kind kind : {List, Book, Toolbar, Book, Dictionary, Footnote, Book, List, Xtc, List, Viewer, White, List,
                        Book, Xtc, Viewer, Dictionary, List})
        clients.emplace_back(kind);
      Client* old = nullptr;
      for (auto& next : clients) {
        if (exitFirst && old) {
          old->leave();
          expect(old->kind == White ? old : nullptr);
        }
        next.show();
        next.show();  // A page turn publishes the same owner again.
        expect(&next);
        if (popup) cover();
        expect(&next);
        if (!exitFirst && old) {
          old->leave();
          expect(&next);
        }
        old = &next;
      }
      old->leave();
      expect(nullptr);
      assert(!Popup::live);
    }
}

// Random orders against the simplest model: the last shown client that has not left.
static void orders() {
  std::mt19937 random(30);
  Client clients[] = {Client(Book), Client(Book),  Client(Xtc),     Client(Viewer),  Client(Dictionary),
                      Client(List), Client(White), Client(Toolbar), Client(Footnote)};
  const Client* model = nullptr;
  for (int step = 0; step < 200000; ++step) {
    auto& client = clients[random() % std::size(clients)];
    switch (random() % 4) {
      case 0:
      case 1:
        client.show();
        model = &client;
        break;
      case 2:
        client.leave();
        if (model == &client && client.kind != White) model = nullptr;
        break;
      default:
        if (model) cover();
    }
    expect(model);
    assert(Popup::live <= 1);
  }
  xp_native_source_publish(nullptr);
  assert(!Popup::live);
}

// A toolbar update outlives the toolbar and the reader. Only the panel gives it back, once.
struct Update : HalDisplay::DeferredBaseline {
  static inline int live = 0;
  Update() : DeferredBaseline{[](DeferredBaseline* p) { delete static_cast<Update*>(p); }} { ++live; }
  ~Update() { --live; }
};
static void pending() {
  for (bool cleanup : {false, true}) {
    Client book(Book), toolbar(Toolbar), list(List);
    X3BandTransfer transfer{};
    assert(!xp_native_pending_baseline());
    book.show();
    display.submit(&transfer);
    assert(!xp_native_pending_baseline());
    auto* update = new Update;
    assert(!display.deferResidentBaseline(nullptr) && display.deferResidentBaseline(update));
    toolbar.show();
    assert(xp_native_pending_baseline() == update);
    auto* second = new Update;
    assert(!display.deferResidentBaseline(second));
    delete second;
    // The toolbar closes and the reader exits. The update stays for the panel.
    toolbar.leave();
    book.leave();
    expect(nullptr);
    assert(xp_native_pending_baseline() == update && Update::live == 1);
    list.show();
    const int finished = RustPanelDriver::finished, cleaned = RustPanelDriver::cleaned;
    display.finishResidentBaseline(cleanup);
    assert(!xp_native_pending_baseline() && !Update::live);
    assert(RustPanelDriver::finished == finished + 1 && RustPanelDriver::cleaned == cleaned + cleanup);
    expect(&list);
    list.leave();
  }
}

int main() {
  owners();
  tour();
  orders();
  pending();
  puts("The source of the screen: 4 groups passed");
}
