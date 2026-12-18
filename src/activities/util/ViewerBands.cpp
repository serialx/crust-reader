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
enum class Prepare : size_t { Capture, Install, Bw, Lsb, Msb, Detach, Bare, Underlay, Diagnostic, Show, Drop };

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
struct Install {
  ResidentImageFrame* frame;
  ViewerPage* page;
};
struct Replay {
  Loan loan;
  ViewerPage* page;
  Frame* confirmation;
  Frame::Popup* popups;
};
struct Diagnostic {
  Loan loan;
  const XpUiScene* scene;
  const XpUiPaint* bindings;
};
static_assert(sizeof(Source) == 24 && sizeof(Loan) == 16 && sizeof(Action) == 20);
static_assert(sizeof(Image) == 12 && sizeof(Install) == 8 && sizeof(Replay) == 28 && sizeof(Diagnostic) == 24);
static_assert(sizeof(Frame::Popup) == 8 && sizeof(ReaderActionLabels) == 12);
static_assert(sizeof(ResidentImageFrame) <= 40 * sizeof(uintptr_t) &&
              alignof(ResidentImageFrame) <= alignof(uintptr_t));

struct Frozen {
  std::unique_ptr<ViewerPage> image;
  XpGlyphTarget target;
  std::unique_ptr<uint8_t[]> scratch;
  static bool paint(void* raw, uint8_t* dest, int first, int count) {
    auto& self = *static_cast<Frozen*>(raw);
    auto t = self.target;
    t.buffer = dest;
    t.bufferLen = count * residentpanel::stride();
    t.originY = first;
    t.rows = count;
    return ViewerPage::logical(self.image.get(), t);
  }
};

bool bare(Replay& request) {
  XpPageTarget target{};
  renderer.pageTarget(target, false);
  target.glyphs.buffer = nullptr;
  target.glyphs.strip = 1;
  Frozen page{std::unique_ptr<ViewerPage>(request.page), target.glyphs, {}};
  const auto& loan = request.loan;
  if (!loan.detached) {
    PresentationRows rows{&page, Frozen::paint};
    loan.use(loan.context, rows);
    return true;
  }
  auto saved = makeUniqueNoThrow<Frozen>(std::move(page));
  if (!saved) return false;
  saved->scratch = makeUniqueNoThrow<uint8_t[]>(DetachedRows::bandHeight * residentpanel::stride());
  if (!saved->scratch) return false;
  static constexpr DetachedRows::Operations ops{
      [](void* raw, int first, int count) -> const uint8_t* {
        auto& rows = *static_cast<Frozen*>(raw);
        return Frozen::paint(raw, rows.scratch.get(), first, count) ? rows.scratch.get() : nullptr;
      },
      [](void* p) { delete static_cast<Frozen*>(p); }};
  loan.detached->adopt(saved.release(), ops);
  return true;
}

bool underlay(Replay& request) {
  std::unique_ptr<Frame> frame(request.confirmation);
  if (!frame) {
    std::unique_ptr<ViewerPage> image(request.page);
    frame = makeUniqueNoThrow<Frame>(renderer, XpUiScene{});
    if (!frame) return false;
    if (image) {
      if (!frame->prepareRaster(ViewerPage::logical, image.release(),
                                [](void* p) { delete static_cast<ViewerPage*>(p); }))
        return false;
    } else if (!frame->prepareWhite())
      return false;
  }
  Frame::Receipt receipt{};
  receipt.popups[0] = request.popups[0];
  receipt.popups[1] = request.popups[1];
  frame->replay(receipt, false);
  const auto& loan = request.loan;
  const bool ok = Frame::deliver(std::move(frame), loan.use, loan.context, loan.detached);
  request.popups[0] = receipt.popups[0];
  request.popups[1] = receipt.popups[1];
  return ok;
}

bool diagnostic(Diagnostic& d) {
  auto frame = makeUniqueNoThrow<Frame>(renderer, *d.scene);
  const auto freeze = [](void* raw, Frame& target, const XpUiCommand& c, XpUiRect clip) {
    const auto& paint = *static_cast<const XpUiPaint*>(raw);
    return target.stamp(paint.resource, paint.context, c, clip);
  };
  auto bindings = *d.bindings;
  bindings.context = const_cast<XpUiPaint*>(d.bindings);
  bindings.resource_valid = [](void* p, uint32_t h, uint32_t g) -> uint8_t {
    const auto& paint = *static_cast<const XpUiPaint*>(p);
    return paint.resource_valid(paint.context, h, g);
  };
  if (!frame || !frame->prepare(bindings, freeze, true)) return false;
  if (d.loan.use || d.loan.detached)
    return Frame::deliver(std::move(frame), d.loan.use, d.loan.context, d.loan.detached);
  if (!frame->install()) return false;
  d.loan.context = frame.release();
  return true;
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
      static constexpr PresentationSource white{nullptr, ResidentImageFrame::replayWhite};
      renderer.publishPresentation(&white);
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
    case Prepare::Install: {
      const auto& install = *static_cast<Install*>(ptr);
      const auto blank = [](void*, const XpGlyphTarget& band, uint8_t) {
        memset(band.buffer, 255, band.bufferLen);
        return true;
      };
      auto* frame =
          new (install.frame) ResidentImageFrame(renderer, install.page ? ViewerPage::raster : +blank, install.page);
      if (frame->install(display.isInverted())) return true;
      std::destroy_at(frame);
      return false;
    }
    case Prepare::Bw:
    case Prepare::Lsb:
    case Prepare::Msb:
      static_cast<ResidentImageFrame*>(ptr)->setPass(operation - static_cast<size_t>(Prepare::Bw));
      return true;
    case Prepare::Detach:
      std::destroy_at(static_cast<ResidentImageFrame*>(ptr));
      return true;
    case Prepare::Bare:
      return bare(*static_cast<Replay*>(ptr));
    case Prepare::Underlay:
      return underlay(*static_cast<Replay*>(ptr));
    case Prepare::Diagnostic:
      return diagnostic(*static_cast<Diagnostic*>(ptr));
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
