// The native painter of a copied dialog, on its last revision, d1875a40a. OptionPopup.cpp held this text.
// h7 and p33 compare app/epub/option_popup/saved.rs with it.
void SavedOptionDialog::paint(GfxRenderer& renderer, int selection, bool hints) const {
  if (hints) paintOptionHints(renderer);
  freeink::ui::InteractionBuffer<1> hits;
  OptionPopup::paintContent<true>(renderer, selection, *this, hits, nullptr);
}
