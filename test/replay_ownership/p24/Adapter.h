// Native services for composed.rs. At activation this text replaces Install, Replay,
// Diagnostic, underlay and diagnostic in ViewerBands.cpp. The test compiles it next to
// the code it replaces.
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
