// d490e7a90, src/components/themes/BaseTheme.cpp
freeink::ui::Rect BaseTheme::headerBand(const GfxRenderer& renderer, const freeink::ui::Rect rect,
                                        freeink::ui::HeaderProps& props) {
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  const auto l = static_cast<int16_t>(left);
  const auto r = static_cast<int16_t>(right);
  // Move the top edge to the shared status slot without moving the header's
  // bottom edge or changing the available content area below it.
  const int16_t shift = static_cast<int16_t>(headerBandTopShift());
  const int16_t offset = static_cast<int16_t>(BoardConfig::ACTIVE.headerOffsetY + shift);
  props.bleed = freeink::ui::Insets{0, r, 0, l};
  const int corner = BoardConfig::ACTIVE.cornerRadius;
  props.status.edgeInset = static_cast<int16_t>(props.status.edgeInset + std::max(0, corner - std::min(left, right)));
  return freeink::ui::Rect{static_cast<int16_t>(rect.x + l), static_cast<int16_t>(rect.y + offset),
                           static_cast<int16_t>(rect.width - l - r), static_cast<int16_t>(rect.height - offset)};
}
