"""Compile production consumer methods with host-only activity ownership stubs."""
import pathlib
import sys
root, output = map(pathlib.Path, sys.argv[1:])
sys.path.insert(0, str(root / 'test/definition_session'))
from definition_oracle import native_text
dictionary = native_text('src/activities/reader/DictionaryDefinitionActivity.cpp')
sys.path.insert(0, str(root / 'test/reader_children'))
from oracle_sources import native_text as reader_text
clip = reader_text('src/activities/reader/ClipSelectionActivity.cpp')
header = reader_text('src/activities/reader/ClipSelectionActivity.h')
def between(text, first, last):
    assert text.count(first) == 1 and text.count(last) == 1, (first, last)
    return text[text.index(first):text.index(last)]
parts = [dictionary[dictionary.index('namespace {'):dictionary.index('bool DictionaryDefinitionActivity::prepareDefinition')]]
parts += [between(dictionary, 'int DictionaryDefinitionActivity::measureSpan(',
                  'bool DictionaryDefinitionActivity::reserveLines(')]
parts += [between(dictionary, 'bool DictionaryDefinitionActivity::buildPlainSelectionPages()',
                  'void DictionaryDefinitionActivity::startSelection(')]
word = between(header, '  using WordBox =', '  static constexpr size_t MAX_SELECTABLE_WORDS')
parts += ['struct ClipSelectionActivity {\n' + word + '''
  enum class Mode { Clip, DefinitionLookup };
  static constexpr size_t MAX_SELECTABLE_WORDS = 240;
  GfxRenderer& renderer;
  std::span<const std::unique_ptr<Page>> pages;
  Mode mode = Mode::DefinitionLookup;
  int fontId, marginLeft = 12, marginTop = 12;
  uint8_t currentPageOffset = 0;
  uint16_t rowCount = 0;
  size_t wordCount = 0;
  std::unique_ptr<WordBox[]> words;
  size_t pageCount() const { return pages.size(); }
  const Page& pageAt(size_t i) const { return *pages[i]; }
  bool extractWords();
  void drawSelection(int first, int last);
};
''']
parts += [between(clip, 'bool ClipSelectionActivity::extractWords()', 'bool ClipSelectionActivity::buildSelectedText(')]
parts += ['void ClipSelectionActivity::drawSelection(int first, int last) {\n' + r'''
  XpUiSelectionState state{};
  xp_ui_selection_init(&state, 0, words.get(), wordCount, 32767, first, last);
  state.page = currentPageOffset;
  XpUiSelectionLayout layout{};
  layout.screen = layout.safe = {0, 0, 32767, 32767};
  layout.touch = 1;
  const auto clip = renderer.getClipRect();
  const XpGlyphTarget target{renderer.getWriteTarget(), HalDisplay::BUFFER_SIZE,
      HalDisplay::DISPLAY_WIDTH, HalDisplay::DISPLAY_HEIGHT, HalDisplay::DISPLAY_WIDTH_BYTES,
      0, HalDisplay::DISPLAY_HEIGHT, {clip[0], clip[1], clip[0] + clip[2], clip[1] + clip[3]},
      static_cast<uint8_t>(renderer.getOrientation()), static_cast<uint8_t>(renderer.getRenderMode()), 0, 0, 0};
  const auto bytes = pageAt(currentPageOffset).sourceBytes();
  XpUiSelectionFrame frame{&state, &layout, words.get(), uint32_t(wordCount), bytes.data(), bytes.size(), fontId,
                           marginLeft, marginTop, false};
  const auto paint = xp_ui_selection_resources(&frame);
  for (uint32_t id = 0; id <= XP_UI_DICT_BOOKMARK + 1; ++id) {
    const bool expected = (id >= XP_UI_DICT_PAGE && id <= XP_UI_DICT_FOOTER) ||
                          (id >= XP_UI_DICT_LOOKUP && id <= XP_UI_DICT_BOOKMARK);
    if (paint.resource_valid(paint.context, id, 1) != expected || paint.resource_valid(paint.context, id, 0) ||
        paint.resource_valid(paint.context, id, 2)) abort();
  }
  const XpUiRect rect{int16_t(clip[0]), int16_t(clip[1]), int16_t(clip[2]), int16_t(clip[3])};
  XpUiCommand command{};
  command.resource = XP_UI_DICT_PAGE;
  paint.resource(paint.context, &target, &command, rect);
  if (!frame.prewarmed || renderer.getFontCacheManager()->isScanning()) abort();
  command.resource = XP_UI_DICT_SELECTION;
  paint.resource(paint.context, &target, &command, rect);
  xp_font_frame_end(renderer.getFontMap().raw());
}
''']
output.write_text('\n'.join(parts))
