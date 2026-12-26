struct LibraryHeader {
  LibraryHeader(const char* text, XpLibraryHeader& hits)
      : renderer(::renderer), textTarget(makeUiTarget(renderer)), title(text), frame(hits) {}
  GfxRenderer& renderer;
  fui::GfxRendererTarget textTarget;
  const char* title;
  XpLibraryHeader& frame;
  struct {
    fui::HeaderProps props;
    fui::InteractionBuffer<24> controls;
  } headerScratch{};
  const char* headerTitle() const { return title; }
  void paintHeader(const XpUiCommand&);
  fui::Rect prepareHeader(const XpUiCommand&, const HeaderSample* = nullptr);
  void drawHeader(fui::Rect, fui::DrawTarget&, bool);
};
static_assert(sizeof(LibraryHeader) <= sizeof(XpLibraryHeader::scratch));
static_assert(alignof(LibraryHeader) <= alignof(uintptr_t));

void LibraryHeader::paintHeader(const XpUiCommand& command) { drawHeader(prepareHeader(command), textTarget, true); }

namespace {
[[gnu::always_inline]] inline fui::Rect libraryHeaderProps(const GfxRenderer& renderer, const XpUiCommand& command,
                                                           const char* title, const HeaderSample* sample,
                                                           fui::HeaderProps& header) {
  const auto& theme = *sharedUiThemeCell().load(std::memory_order_acquire);
  header.title = title;
  header.titleText = theme.titleText;
  header.titleText.align = theme.headerTitleAlign;
  header.sidePadding = theme.headerSidePadding;
  header.minTouchSize = theme.minTouchSize;
  header.styles = theme.popup;
  if (header.styles.normal.border.kind == fui::PaintKind::None && theme.headerUnderline > 0) {
    header.styles.normal.border = fui::Paint::solid(fui::Color::Black);
    header.styles.normal.borderWidth = theme.headerUnderline;
  }
  header.trailingStyles = fui::plainStyles(fui::Paint::solid(fui::Color::Black));
  header.borderEdges = fui::EdgeBottom;
  GUI.applyHeaderStatus(renderer, header, sample);
  if (command.style & 1) {
    header.leadingIcon = fui::bitmapFromIcon(icon_header_back_32);
    header.leadingAction = 6;
  }
  if (command.style & 2) {
    header.trailingIcon = fui::bitmapFromIcon(icon_search_32);
    header.trailingAction = 4;
  }
  if (command.style & 4) {
    header.trailingAdjacentIcon = fui::bitmapFromIcon(icon_refresh_cw_32);
    header.trailingAdjacentAction = 5;
  }
  const auto& r = command.rect;
  return BaseTheme::headerBand(renderer, {r.x, r.y, r.w, r.h}, header);
}

}  // namespace

fui::Rect LibraryHeader::prepareHeader(const XpUiCommand& command, const HeaderSample* sample) {
  std::destroy_at(&headerScratch.props);
  return libraryHeaderProps(renderer, command, headerTitle(), sample, *std::construct_at(&headerScratch.props));
}

inline __attribute__((always_inline)) void LibraryHeader::drawHeader(fui::Rect band, fui::DrawTarget& target,
                                                                     bool publish) {
  const auto& header = headerScratch.props;
  const auto device = textTarget.deviceContext();
  static constexpr fui::InputSnapshot input{};
  std::destroy_at(&headerScratch.controls);
  auto& controls = *std::construct_at(&headerScratch.controls);
  fui::Frame<24> surface(target, device, input, controls);
  paintUiHeader(surface, band, header);
  if (!publish) return;
  frame.headerCount = std::min<size_t>(controls.count(), 3);
  for (uint8_t i = 0; i < frame.headerCount; ++i) {
    const auto& c = controls.data()[i];
    frame.headerControls[i] = {
        {c.rect.x, c.rect.y, c.rect.width, c.rect.height}, c.value, static_cast<uint8_t>(c.action), {0, 0, 0}};
  }
}

// End header painter
// A sleep copy has no hits to lend its scratch, so the props and the prepared target are allocated.
[[gnu::noinline]] static bool paintSleepHeader(const XpUiCommand& c, XpUiRect clip, const char* title,
                                               const HeaderSample& sample) {
  struct Chrome {
    fui::HeaderProps props{};
    fui::Rect band{};
    PreparedGfxTarget target;
    fui::DeviceContext device;
    Chrome(GfxRenderer& renderer, const UIScaleSpec& fonts)
        : target(renderer, fonts.smallFontId, fonts.bodyFontId, fonts.titleFontId, SMALL_FONT_ID),
          device(makeUiTarget(renderer).deviceContext()) {}
  };
  auto chrome = makeUniqueNoThrow<Chrome>(renderer, uiScaleSpec());
  if (!chrome) return false;
  chrome->band = libraryHeaderProps(renderer, c, title, &sample, chrome->props);
  renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
  fui::InteractionBuffer<1> hits;
  fui::InputSnapshot input{};
  fui::Frame<1> surface(chrome->target.targetForPass(), chrome->device, input, hits);
  fui::header(surface, chrome->band, chrome->props);
  return true;
}

// Rust opened a recording scope without a clip, because the header is measured before it is clipped.
// The first picture publishes the controls.
extern "C" bool xp_native_library_header(const XpUiCommand* command, const XpUiRect* clip, const char* title,
                                         const HeaderSample* sample, XpLibraryHeader* hits, bool publish) {
  const auto previous = renderer.getClipRect();
  bool painted = true;
  if (hits) {
    auto* scratch = new (hits->scratch) LibraryHeader(title, *hits);
    const auto band = scratch->prepareHeader(*command, sample);
    renderer.setClipRect(clip->x, clip->y, clip->w, clip->h);
    RecordingUiTarget target(scratch->textTarget, scratch->renderer);
    scratch->drawHeader(band, target, publish);
    std::destroy_at(scratch);
  } else {
    painted = paintSleepHeader(*command, *clip, title, *sample);
  }
  renderer.setClipRect(previous[0], previous[1], previous[2], previous[3]);
  return painted;
}
