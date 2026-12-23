#include "ViewerImagePresentation.h"
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include "ViewerBands.h"
#include "components/ReaderActionPresentation.h"

extern GfxRenderer renderer;

namespace viewer {
namespace {
using Frame = ListBandPresentation;

// Wire layouts and operation order mirror app/viewer/device/bands.rs.
// Reader source operations 0..5 belong to the reader and its toolbar.
enum class SourceOp : uint8_t { Publish = 6, Replay, Forget, White };
enum class Prepare : size_t { Capture, Compose, Lend, Show, Drop };

// The Rust session owns the live source and action labels. Only the
// independently decoded pixels and their masks may outlive that session.
struct Source {
  PresentationSource root;
  PresentationSource::Replay bare;
  ReaderActionLabels actions;
};
struct Loan {
  PresentationSource::Use use;
  void* context;
  DetachedRows* detached;
  bool repeat;
};
struct Action {
  Source* source;
  Loan loan;
};
struct Image {
  ViewerPage* page;
  ViewerRows rows;
  uint8_t hints;
  bool monoOnly, mask;
};
static_assert(sizeof(Source) == 24 && sizeof(Loan) == 16 && sizeof(Action) == 20);
static_assert(sizeof(Image) == 12);
static_assert(sizeof(Frame::Popup) == 8 && sizeof(ReaderActionLabels) == 12);

// One native list frame that composed.rs owns between these calls.
struct Compose {
  ViewerPage* image;
  const XpUiScene* scene;
  const XpUiPaint* bindings;
  Frame* frame;
};
struct Lend {
  Loan loan;
  Frame* frame;
  Frame::Popup* popups;
};
static_assert(sizeof(Compose) == 16 && sizeof(Lend) == 24);

// Keep the scene copy and its bindings out of the popup path.
[[gnu::noinline]] bool composeScene(Compose& c) {
  auto frame = makeUniqueNoThrow<Frame>(renderer, *c.scene);
  const auto freeze = [](void* raw, Frame& target, const XpUiCommand& command, XpUiRect clip) {
    const auto& paint = *static_cast<const XpUiPaint*>(raw);
    return target.stamp(paint.resource, paint.context, command, clip);
  };
  auto bindings = *c.bindings;
  bindings.context = const_cast<XpUiPaint*>(c.bindings);
  bindings.resource_valid = [](void* p, uint32_t h, uint32_t g) -> uint8_t {
    const auto& paint = *static_cast<const XpUiPaint*>(p);
    return paint.resource_valid(paint.context, h, g);
  };
  if (!frame || !frame->prepare(bindings, freeze, true)) return false;
  c.frame = frame.release();
  return true;
}

[[gnu::noinline]] bool compose(Compose& c) {
  std::unique_ptr<ViewerPage> image(c.image);
  auto frame = makeUniqueNoThrow<Frame>(renderer, XpUiScene{});
  if (!frame) return false;
  if (!(image ? frame->prepareRaster(ViewerPage::logical, image.release(),
                                     [](void* p) { delete static_cast<ViewerPage*>(p); })
              : frame->prepareWhite()))
    return false;
  c.frame = frame.release();
  return true;
}

[[gnu::noinline]] bool lend(Lend& l) {
  std::unique_ptr<Frame> frame(l.frame);
  const auto& loan = l.loan;
  if (!l.popups) return Frame::deliver(std::move(frame), loan.use, loan.context, loan.detached);
  Frame::Receipt receipt{};
  receipt.popups[0] = l.popups[0];
  receipt.popups[1] = l.popups[1];
  frame->replay(receipt, false);
  const bool ok = Frame::deliver(std::move(frame), loan.use, loan.context, loan.detached);
  l.popups[0] = receipt.popups[0];
  l.popups[1] = receipt.popups[1];
  return ok;
}
}  // namespace

bool source(void* ptr, uint8_t operation) {
  switch (static_cast<SourceOp>(operation)) {
    case SourceOp::Publish: {
      const auto& root = static_cast<Source*>(ptr)->root;
      renderer.publishPresentation(root.owner, root.replay);
      return true;
    }
    case SourceOp::Replay: {
      auto& request = *static_cast<Action*>(ptr);
      auto& s = *request.source;
      const auto& loan = request.loan;
      return ReaderActionPresentation::replay(
          renderer, s.root, s.bare, s.actions,
          [](void* owner, const ReaderActionLabels& value) {
            static_cast<Source*>(owner)->actions = value;
            return true;
          },
          loan.use, loan.context, loan.detached, loan.repeat);
    }
    case SourceOp::Forget:
      renderer.forgetDirectPresentation(ptr);
      return true;
    case SourceOp::White: {
      renderer.publishPresentation(static_cast<const PresentationSource*>(ptr));
      return true;
    }
    default:
      return false;
  }
}

// The simple-band caller retains stack storage for the installed source
// until the synchronous transfer finishes. It also owns the pass sequence.
bool prepare(void* ptr, size_t operation) {
  switch (static_cast<Prepare>(operation)) {
    case Prepare::Capture: {
      const auto& image = *static_cast<Image*>(ptr);
      image.page->rows = image.rows;
      return !image.mask || image.page->captureHints(image.rows, image.hints, image.monoOnly);
    }
    case Prepare::Compose: {
      auto& request = *static_cast<Compose*>(ptr);
      return request.scene ? composeScene(request) : compose(request);
    }
    case Prepare::Lend:
      return lend(*static_cast<Lend*>(ptr));
    case Prepare::Show:
      return static_cast<Frame*>(ptr)->install();
    case Prepare::Drop:
      delete static_cast<Frame*>(ptr);
      return true;
    default:
      return false;
  }
}
}  // namespace viewer
#endif
