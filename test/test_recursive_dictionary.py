"""Run production dictionary navigation and plain-page preparation with bounded host stubs.

Run: python3 test/test_recursive_dictionary.py (requires a C++20 compiler).
"""
from pathlib import Path
import hashlib
import json
import re
import subprocess
import sys
import tempfile
ADAPTER = Path(__file__).resolve().parent
ROOT = Path(__import__("os").environ.get("XP_RETIREMENT_REPO", ADAPTER.parent)).resolve()
sys.path.insert(0, str(ROOT / "test"))
sys.path.insert(0, str(ROOT / "test/reader_children"))
from oracle_sources import native_text
from rust_host import rust_link_flags
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_app_results import make_source as app_result_source
sys.path.insert(0, str(ROOT / "test/definition_session"))
from definition_oracle import native_text as definition_text
viewer = definition_text("src/activities/reader/DictionaryDefinitionActivity.cpp")
header = definition_text("src/activities/reader/DictionaryDefinitionActivity.h")
selector = native_text('src/activities/reader/ClipSelectionActivity.h')


def block(source, signature, semicolon=False):
    start = source.index(signature)
    opening = source.index("{", start)
    depth = 1
    end = opening + 1
    while depth:
        depth += (source[end] == "{") - (source[end] == "}")
        end += 1
    return source[start:end + int(semicolon)]


methods = "\n".join(block(viewer, signature) for signature in (
    "bool DictionaryDefinitionActivity::prepareDefinition",
    "bool DictionaryDefinitionActivity::layoutHtmlPages",
    "int DictionaryDefinitionActivity::measureSpan",
    "bool DictionaryDefinitionActivity::reserveLines",
    "bool DictionaryDefinitionActivity::wrapText",
    "void DictionaryDefinitionActivity::showMessage",
    "bool DictionaryDefinitionActivity::restoreCurrentDefinition",
    "void DictionaryDefinitionActivity::navigateDefinition",
    "bool DictionaryDefinitionActivity::buildPlainSelectionPages",
    "void DictionaryDefinitionActivity::startSelection",
    "XpDefinitionSelection DictionaryDefinitionActivity::prepareSelectionResult",
    "uint8_t DictionaryDefinitionActivity::acceptSelectionResult",
))
# The small widget fixture hands native launches to its local child slot; real App
# ownership and publication are exercised by definition_session/composition.py.
methods = methods.replace("void DictionaryDefinitionActivity::startSelection(const int x, const int y) {",
                          "void DictionaryDefinitionActivity::startSelection(const int x, const int y) {\n  widgetViewer = this;")
methods = methods.replace("xp_app_event(&event)", "widgetEvent(&event)")
# Spell out the frozen fixture's implicit aggregate initialization for Clang 22.
methods = methods.replace("XpAppEvent event{.kind = XP_APP_ADOPT_PUSH};",
                          "XpAppEvent event{.kind = XP_APP_ADOPT_PUSH, .value = {}};")
structs = "\n".join(block(header, f"struct {name} {{", True) for name in (
    "Line", "BodyArea", "Definition", "HistoryEntry", "LookupState"
))
location = block((ROOT / "src/util/Dictionary.h").read_text(), "struct DictLocation {", True)
marker = next(line for line in (ROOT / "src/util/Dictionary.h").read_text().splitlines()
              if "DICTIONARY_PLAIN_HEADWORD_MARKER =" in line)
selection = block(selector, "struct Selection {", True)
plain_scratch = block(viewer, "struct DictionaryDefinitionActivity::PlainSelectionLine {", True)
constants = viewer.split("namespace {", 1)[1].split("}  // namespace", 1)[0]
# The harness copies every constant but only some methods; clang's -Wall flags the unused ones.
constants = re.sub(r"^constexpr ", "[[maybe_unused]] constexpr ", constants, flags=re.MULTILINE)
navigation = block(viewer, "void DictionaryDefinitionActivity::applyNavigation")
loop = block(viewer, "void DictionaryDefinitionActivity::loop()")
input_prefix = loop[loop.index("  int x = 0, y = 0;"):loop.index("  XpUiEffect effect;")]
physical = (ROOT / "src/activities/reader/RustEpubResources.cpp").read_text()
layout_callback = block(physical, ".child_definition_layout = ").split(" = ", 1)[1]
if '--mutate-hold-padding' in sys.argv:
    layout_callback = layout_callback.replace('containsUnpadded(', 'contains(')
input_prefix = input_prefix.replace('HeaderBackTapTarget::contains(x, y)', 'holdFixture::nativeHeaderHold(x, y)')
if '--mutate-input-order' in sys.argv:
    input_prefix = input_prefix.replace('  auto input = dictionaryUiInput(mappedInput);\n', '')
    input_prefix = input_prefix.replace('  input.touch_x', '  auto input = dictionaryUiInput(mappedInput);\n  input.touch_x', 1)
back_handler = input_prefix + r'''
  XpUiDefinitionState state{};
  state.lookup = lookup != nullptr;
  state.history_depth = lookup ? lookup->depth : 0;
  state.page = content.currentPage;
  state.pages = content.totalPages;
  const auto effect = xp_ui_definition_update(&state, &input, tap, longPress,
      headerLongPress, 528, SETTINGS.touchReaderControls);
  applyNavigation(effect, x, y);
'''
methods += "\n" + navigation
lookup_source = native_text("src/activities/reader/DictionaryWordSelectActivity.cpp")
definition_result = block(lookup_source, "[this](const ActivityResult& result)")
parent_adapter = ADAPTER / 'recursive_dictionary_owner.inc'
if not parent_adapter.is_file():
    raise SystemExit('Missing required recursive_dictionary_owner.inc App composition fixture')
reader_owner = parent_adapter.read_text()
for retired in ('xp_ui_reader_child(', 'XpUiReaderChildServices'):
    assert retired not in reader_owner, retired
reader_constants = "\n".join(re.findall(
    r"^constexpr unsigned long (?:GO_HOME_MS|GO_BACK_OR_HOME_MS) = [^;]+;",
    (ROOT / "test/reader_lifecycle/legacy_utils.inc").read_text(), re.MULTILINE))
reader_constants = re.sub(r'^constexpr ', '[[maybe_unused]] constexpr ', reader_constants, flags=re.MULTILINE)
inline_source = definition_text('src/activities/reader/RustReaderLookup.cpp')
inline_entry = '\n'.join(block(inline_source, signature, signature.startswith('struct ')) for signature in (
    'struct Definition {', 'Definition* construct(', 'void* definitionPlain(', 'void definitionDrop('
))
constructor = header[header.index('  explicit DictionaryDefinitionActivity('):header.index('  bool enableLookup(')]
constructor = constructor.replace(".text = std::move(definition)}",
                                  ".text = std::move(definition), .pages = {}, .lines = {}, .selection = {}}")
harness = r'''
#include <algorithm>
#include <xp_ui_reader.h>
#include <array>
#include <cassert>
#include <cstdint>
#include <cstring>
#include <functional>
#include <map>
#include <memory>
#include <span>
#include <string>
#include <vector>
#include <BidiUtils.h>
#include <xp_ui_dictionary.h>
#include <xp_epub_session.h>
#include <new>
#include <Utf8.h>
#include <Memory.h>
#include "activities/ActivityResult.h"
#include "definition_session/legacy_wire.h"
#include "activities/reader/DefinitionQuery.h"
#include "components/HeaderBackTapTarget.h"
#define LOG_ERR(...) ((void)0)
template<typename... Args> void logDebug(Args&&...) {}
#define LOG_DBG(...) logDebug(__VA_ARGS__)

''' + constants + '\nnamespace ReaderUtils {\n' + reader_constants + '}\n' + marker + '\n' + r'''

enum class StrId { STR_DICT_LOOKING_UP, STR_DICT_NOT_FOUND, STR_DICT_LOW_MEMORY, STR_DICT_READ_FAILED,
                   STR_DICT_DECOMPRESS_ERROR, STR_DICT_RESTORE_FAILED, STR_DICT_HISTORY_FULL };
struct RenderLock { ~RenderLock() {} };
unsigned long millis() { return 0; }
struct HalMemory {
  struct Heap { size_t freeBytes = 1024 * 1024, largestBlockBytes = 1024 * 1024; };
  static inline size_t available = 1024 * 1024;
  static Heap getDefaultHeap() { return {available, available}; }
  static Heap getInternalHeap() { return getDefaultHeap(); }
};
struct EpdFontFamily { enum Style { REGULAR, BOLD }; };
struct BlockStyle { bool isRtl = false; };
struct TextBlock {
  struct SourceRange { uint32_t start, end; };
  struct LinkSpan {};
  std::vector<std::string> words;
  std::vector<int16_t> positions;
  std::vector<SourceRange> ranges;
  TextBlock(const std::vector<std::string>& words, const std::vector<int16_t>& positions,
            const std::vector<EpdFontFamily::Style>&, const std::vector<uint8_t>&,
            const std::vector<uint16_t>&, BlockStyle, std::vector<std::string>, std::vector<LinkSpan>,
            const std::vector<SourceRange>& ranges) : words(words), positions(positions), ranges(ranges) {}
  bool valid() const { return true; }
};
struct PageElement { virtual ~PageElement() = default; };
struct PageLine : PageElement {
  std::unique_ptr<TextBlock> block;
  int y;
  PageLine(std::unique_ptr<TextBlock> block, int, int y) : block(std::move(block)), y(y) {}
};
struct Page {
  std::vector<std::unique_ptr<PageElement>> elements;
  static size_t plainLineAllocationSize(size_t bytes, size_t) { return bytes + sizeof(Page); }
};
// Keep navigation assertions independent of the page codec, covered by page/line goldens.
struct LinePageBuilder {
  std::unique_ptr<Page> page;
  static size_t capacityForLines(size_t lines, size_t words, size_t textBytes) {
    return xp_page_line_capacity(lines, words, textBytes, 0, 0, 0);
  }
  explicit LinePageBuilder(size_t) {}
  bool reset() { page = std::make_unique<Page>(); return true; }
  bool addLine(const XpParaLine& line, int16_t x, int16_t y) {
    std::vector<std::string> words;
    std::vector<TextBlock::SourceRange> ranges;
    for (size_t i = 0; i < line.count; ++i) {
      words.emplace_back(reinterpret_cast<const char*>(line.text.data) + line.offsets[i]);
      ranges.push_back({line.sources[i * 2], line.sources[i * 2 + 1]});
    }
    auto block = std::make_unique<TextBlock>(words,
        std::vector<int16_t>(line.positions, line.positions + line.count),
        std::vector<EpdFontFamily::Style>{}, std::vector<uint8_t>{}, std::vector<uint16_t>{},
        BlockStyle{}, std::vector<std::string>{}, std::vector<TextBlock::LinkSpan>{}, ranges);
    page->elements.push_back(std::make_unique<PageLine>(std::move(block), x, y));
    return true;
  }
  std::unique_ptr<Page> finish() { return std::move(page); }
};
struct FontCacheManager {
  bool released = false;
  void releaseSdFontCaches() { released = true; }
};
struct Renderer {
  FontCacheManager cache;
  FontCacheManager* getFontCacheManager() { return &cache; }
  int getTextAdvanceX(int, const char* text, EpdFontFamily::Style) const {
    const auto* ptr = reinterpret_cast<const unsigned char*>(text);
    int width = 0;
    while (*ptr) { utf8NextCodepoint(&ptr); ++width; }
    return width;
  }
  void ensureSdCardFontReady(int, const char*, int) { cache.released = false; }
  int getSpaceWidth(int, EpdFontFamily::Style) const { return 1; }
  int getLineHeight(int, float) const { return 10; }
};
struct Settings {
  bool touchReaderControls = true;
  int getReaderFontId() const { return 0; }
} SETTINGS;
struct MappedInputManager {
  enum class Button { Back };
  bool touch = false;
  bool released = false;
  unsigned long heldMs = 0;
  bool longPress = false;
  bool tap = false;
  bool contactSuppressed = false;
  int touchX = 0, touchY = 0;
  bool wasReleased(Button) const { return released; }
  unsigned long getHeldTime() const { return heldMs; }
  bool wasScreenTapped(int& x, int& y) {
    if (!tap || contactSuppressed) return false;
    x = touchX; y = touchY; heldMs = 100;
    return true;
  }
  bool wasScreenLongPress(int& x, int& y) {
    if (!longPress) return false;
    longPress = false;
    contactSuppressed = true;
    x = touchX;
    y = touchY;
    return true;
  }
};
XpUiInput dictionaryUiInput(const MappedInputManager& input) {
  XpUiInput frame{};
  frame.released = input.wasReleased(MappedInputManager::Button::Back) ? XP_UI_BACK : 0;
  frame.held_ms = input.getHeldTime();
  return frame;
}
''' + location + r'''
struct Dictionary {
  enum class LookupResult { Found, NotFound, LowMemory, ReadError, Decompress };
  std::map<uint32_t, std::string> entries;
  bool failRead = false;
  unsigned failuresRemaining = 0;
  LookupResult failure = LookupResult::ReadError;
  std::function<bool()> canRead;
  unsigned reads = 0;
  bool readDefinition(DictLocation location, std::string& text, LookupResult* result) {
    ++reads;
    if (canRead && !canRead()) { *result = LookupResult::LowMemory; return false; }
    if (failuresRemaining) { --failuresRemaining; *result = failure; return false; }
    if (failRead) { *result = LookupResult::ReadError; return false; }
    text = entries.at(location.offset);
    return true;
  }
  bool lookup(const char* word, std::string& text, std::string& headword, LookupResult* result) {
    lastQuery = word;
    if (std::strcmp(word, "missing") == 0) { *result = LookupResult::NotFound; return false; }
    // A synonym selects entry 20, although both entries have the displayed headword "same".
    // The .syn path shows the word that was looked up, the .idx path the stored
    // headword — so looking the displayed headword up again finds the same entry.
    const bool synonym = std::strcmp(word, "alias") == 0;
    const DictLocation location{synonym ? uint32_t{20} : uint32_t{10}, 10, true, false};
    headword = synonym ? word : "same";
    return readDefinition(location, text, result);
  }
  std::string lastQuery;
};
struct ClipSelectionActivity {
''' + selection + r'''
  template<typename... Args> explicit ClipSelectionActivity(Args&&...) {}
};
bool styledAvailable = false;
bool buildDictionaryHtmlPages(Renderer& renderer, const std::string&, uint16_t, uint16_t,
                               std::vector<std::unique_ptr<Page>>& pages) {
  renderer.cache.released = false;
  if (!styledAvailable) return false;
  for (int i = 0; i < 4; ++i) pages.push_back(std::make_unique<Page>());
  return true;
}
std::string htmlToPlainText(const std::string& text, char) { return text; }
using GfxRenderer = Renderer;
namespace holdFixture {
static GfxRenderer layoutRenderer;
static GfxRenderer* target = &layoutRenderer;
static XpUiDefinitionLayout dictionaryUiDefinitionLayout(GfxRenderer&) { return {}; }
static bool nativeHeaderHold(int x, int y) {
  XpUiDefinitionLayout layout{};
  return (''' + layout_callback + r''')(&layout, x, y);
}
}  // namespace holdFixture
struct RustActivityAdapter {
  RustActivityAdapter() = default;
  RustActivityAdapter(const char*, GfxRenderer&, MappedInputManager&) {}
};
struct DictionaryDefinitionActivity;
static DictionaryDefinitionActivity* widgetViewer;
struct SelectionOwner {
  std::unique_ptr<ClipSelectionActivity> activity;
  bool clipSelection = false;
};
static auto ownLegacy(std::unique_ptr<ClipSelectionActivity> child) {
  return std::make_unique<SelectionOwner>(SelectionOwner{std::move(child)});
}
static XpAppEventResult widgetEvent(const XpAppEvent*);
struct DictionaryDefinitionActivity : RustActivityAdapter {
  DictionaryDefinitionActivity() = default;
''' + constructor + r'''
  struct PlainSelectionLine;
''' + structs + r'''
  Renderer renderer;
  MappedInputManager mappedInput;
  Definition content;
  bool htmlDefinition = false;
  std::unique_ptr<LookupState> lookup;
  StrId message{};
  unsigned long messageTime = 0;
  bool messageVisible = false;
  bool initialLayoutFailed = false;
  bool finished = false;
  bool selectionOpened = false;
  bool rejected = false;
  bool rustSceneRejected() const { return rejected; }
  ActivityResult result;
  std::unique_ptr<ClipSelectionActivity> child;
  ActivityResultHandler callback;
  BodyArea bodyArea() const { return {0, 0, 12, 20}; }
  void requestUpdate() {}
  void requestUpdateAndWait() {}
  void finish() { finished = true; }
  void setResult(ActivityResult&& next) { result = std::move(next); }
  void openDictionaryWordSelect() { selectionOpened = true; }
  void applyNavigation(const XpUiEffect&, int x, int y);
  void handleBack() { ''' + back_handler + r''' }
  void onDefinitionResult(const ActivityResult& child) { (''' + definition_result + r''')(child); }
  void onLookupResult(const ActivityResult& child);
  void startActivityForResult(std::unique_ptr<ClipSelectionActivity> next, ActivityResultHandler handler) {
    child = std::move(next);
    callback = std::move(handler);
  }
  bool prepareDefinition(Definition&, bool forcePlain = false);
  bool layoutHtmlPages(Definition&);
  bool reserveLines(Definition&, size_t);
  bool wrapText(Definition&);
  int measureSpan(int, const char*, size_t, EpdFontFamily::Style = EpdFontFamily::REGULAR) const;
  void showMessage(StrId);
  void navigateDefinition(bool);
  bool restoreCurrentDefinition(bool);
  bool buildPlainSelectionPages();
  void startSelection(int x = -1, int y = -1);
  XpDefinitionSelection prepareSelectionResult(const ActivityResult&);
  uint8_t acceptSelectionResult(XpDefinitionSelection);
};
static XpAppEventResult widgetEvent(const XpAppEvent* event) {
  assert(event->kind == XP_APP_ADOPT_PUSH && widgetViewer);
  auto* owner = static_cast<SelectionOwner*>(event->value.adopt_push);
  widgetViewer->child = std::move(owner->activity);
  delete owner;
  return XP_APP_ACCEPTED;
}
''' + methods + reader_owner + r'''
struct XpEpubDefinitionStorage { uintptr_t words[111]; };
struct OwnedLegacyActivity {
  std::unique_ptr<DictionaryDefinitionActivity> activity;
};
namespace readerLookup {
''' + inline_entry + r'''
}
void plainEntry() {
  GfxRenderer renderer;
  MappedInputManager input;
  const std::string original(4097, 'a');
  const char title[] = "clipping";
  struct Fill {const std::string* original; uint8_t* target = nullptr; bool fail = false;} fill{&original};
  const auto copy = [](void* context, uint8_t* target, uint32_t size) -> uint8_t {
    auto& state = *static_cast<Fill*>(context);
    assert(size == state.original->size());
    state.target = target;
    std::memcpy(target, state.original->data(), size);
    return !state.fail;
  };
  XpEpubDefinitionStorage storage{};
  auto* adapter = static_cast<OwnedLegacyActivity*>(readerLookup::definitionPlain(
      &storage, {reinterpret_cast<const uint8_t*>(title), sizeof(title)-1}, original.size(), copy,
      &fill, renderer, input));
  assert(adapter && reinterpret_cast<void*>(adapter) == &storage);
  auto& view = *adapter->activity;
  assert(view.content.text == original && view.content.headword == title && !view.htmlDefinition);
  assert(reinterpret_cast<const uint8_t*>(view.content.text.data()) == fill.target);
  assert(view.prepareDefinition(view.content));
  DictionaryDefinitionActivity native(renderer, input, title, original, false);
  assert(native.prepareDefinition(native.content));
  assert(view.content.lines.size() == native.content.lines.size());
  for (size_t i=0; i<view.content.lines.size(); ++i) {
    const auto a=view.content.lines[i], b=native.content.lines[i];
    assert(a.start==b.start && a.len==b.len && a.bold==b.bold);
  }
  readerLookup::definitionDrop(&storage);
  fill.fail=true;
  assert(!readerLookup::definitionPlain(&storage, {}, original.size(), copy, &fill, renderer, input));
}
int main() {
  plainEntry();
  Dictionary dictionary;
  dictionary.entries = {{10, "first entry one two three four five six"}, {20, "other definition"}};
  DictionaryDefinitionActivity view;
  view.lookup = std::make_unique<DictionaryDefinitionActivity::LookupState>(dictionary);
  view.lookup->query = "same";
  view.content.headword = "same";
  view.content.text = dictionary.entries.at(10);
  assert(view.prepareDefinition(view.content));
  view.content.currentPage = 1;
  view.content.selectionPage = 0;
  view.content.selection = {0, 1, 2, 0, true};
  // Rejection after a resource wait must not replace the definition or open selection.
  view.rejected = true;
  view.lookup->pendingWord = "alias";
  view.navigateDefinition(false);
  assert(view.lookup->pendingWord.empty() && view.lookup->depth == 0);
  assert(view.content.text == dictionary.entries.at(10));
  view.startSelection();
  assert(!view.child && view.content.selection.valid);
  view.rejected = false;
  // On C3 the inflate window must fit before another definition is allocated.
  dictionary.canRead = [&] {
    return view.content.text.empty() && view.content.text.capacity() == std::string{}.capacity() &&
           view.content.pages.capacity() == 0 && view.content.lines.capacity() == 0 &&
           view.renderer.cache.released;
  };
  view.lookup->pendingWord = "alias";
  view.navigateDefinition(false);
  assert(view.lookup->depth == 1 && view.content.text == dictionary.entries.at(20));
  assert(view.content.text == "other definition");
  dictionary.failRead = true;
  view.navigateDefinition(true);
  assert(view.finished && view.lookup->depth == 1);
  view.finished = false;
  dictionary.failRead = false;
  view.navigateDefinition(true);
  assert(view.lookup->depth == 0 && view.content.text == dictionary.entries.at(10));
  assert(view.content.currentPage == 1 && view.content.selection.valid);
  assert(view.content.selection.lastPage == 1 && view.content.selection.firstWord == 2);
  view.lookup->pendingWord = "missing";
  view.navigateDefinition(false);
  assert(view.lookup->depth == 0 && view.content.currentPage == 1);
  assert(view.message == StrId::STR_DICT_NOT_FOUND);
  assert(view.content.text == dictionary.entries.at(10) && view.content.selection.valid && !view.finished);
  // A transient read/inflate failure restores the current entry without pushing history.
  for (auto failure : {Dictionary::LookupResult::ReadError, Dictionary::LookupResult::LowMemory,
                       Dictionary::LookupResult::Decompress}) {
    dictionary.failure = failure;
    dictionary.failuresRemaining = 1;
    view.lookup->pendingWord = "alias";
    view.navigateDefinition(false);
    assert(!view.finished && view.lookup->depth == 0 && view.content.text == dictionary.entries.at(10));
    assert(view.content.text == dictionary.entries.at(10) && view.content.currentPage == 1);
    assert(view.content.selection.valid);
  }
  // If neither the new entry nor recovery can be laid out, leave lookup safely.
  HalMemory::available = 0;
  view.lookup->pendingWord = "alias";
  view.navigateDefinition(false);
  assert(view.lookup->depth == 0 && view.content.text == dictionary.entries.at(10) && view.content.currentPage == 1);
  assert(view.finished);
  view.finished = false;
  HalMemory::available = 1024 * 1024;
  assert(view.prepareDefinition(view.content));
  view.content.currentPage = 1;
  // Cycles consume ordinary slots. Refusing lookup 17 must not read SD or change the stack.
  for (int i = 0; i < 16; ++i) { view.lookup->pendingWord = "alias"; view.navigateDefinition(false); }
  assert(view.lookup->depth == 16);
  view.startSelection();
  ClippingResult selected;
  selected.action = ClippingResult::Action::Lookup;
  selected.text = "alias";
  view.child.reset();
  const unsigned reads = dictionary.reads;
  assert(view.acceptSelectionResult(view.prepareSelectionResult(ActivityResult{std::move(selected)})));
  assert(view.lookup->depth == 16 && view.lookup->pendingWord.empty() && dictionary.reads == reads);
  assert(view.message == StrId::STR_DICT_HISTORY_FULL);
  for (int i = 0; i < 16; ++i) view.navigateDefinition(true);
  assert(view.lookup->depth == 0 && view.content.text == dictionary.entries.at(10) && view.content.currentPage == 1);
  // Going back replays the synonym query.
  view.content = {};
  view.lookup->query = "alias";
  view.content.headword = "alias";
  view.content.text = dictionary.entries.at(20);
  assert(view.prepareDefinition(view.content));
  view.lookup->pendingWord = "same";
  view.navigateDefinition(false);
  assert(view.content.text == dictionary.entries.at(10));
  view.navigateDefinition(true);
  assert(view.content.text == dictionary.entries.at(20));
  // Back must exit if the original styled position cannot be restored.
  view.htmlDefinition = styledAvailable = true;
  view.content.text = dictionary.entries.at(10);
  assert(view.prepareDefinition(view.content));
  view.lookup->pendingWord = "alias";
  view.navigateDefinition(false);
  styledAvailable = false;
  view.navigateDefinition(true);
  // The styled path hands the text to the pages, and a failed restore releases
  // the payload, so only the history depth and the headword survive here.
  assert(view.lookup->depth == 1 && view.content.headword == "alias");
  assert(view.finished);
  view.finished = false;
  styledAvailable = true;
  view.navigateDefinition(true);
  assert(view.lookup->depth == 0 && !view.content.pages.empty());
  // A plain-text parent stays plain even when styled layout becomes available later.
  view.content = {};
  view.content.headword = "same";
  view.content.text = dictionary.entries.at(10);
  assert(view.prepareDefinition(view.content, true));
  view.lookup->pendingWord = "alias";
  view.navigateDefinition(false);
  view.navigateDefinition(true);
  assert(view.content.pages.empty());
  // The plain adapter keeps byte ranges, CJK character boundaries, line positions, and page boundaries.
  view.htmlDefinition = false;
  view.content = {};
  view.content.text = "one two\n你好世\nthree four\nfive six\nseven eight\nnine ten\neleven";
  assert(view.prepareDefinition(view.content));
  assert(view.buildPlainSelectionPages() && view.lookup->selectionPages.size() == 3);
  const auto& lines = view.lookup->selectionPages[0]->elements;
  const auto& first = static_cast<const PageLine&>(*lines[0]);
  const auto& cjk = static_cast<const PageLine&>(*lines[1]);
  assert(first.block->words == std::vector<std::string>({"one", "two"}));
  assert(first.block->positions == std::vector<int16_t>({0, 4}));
  assert(cjk.block->words == std::vector<std::string>({"你", "好", "世"}));
  assert(cjk.y == 10 && cjk.block->ranges[0].start == 8 && cjk.block->ranges[1].start == 11);
  view.lookup->selectionPages.clear();
  view.content = {};
  view.content.text = "אחד שני";
  assert(view.prepareDefinition(view.content) && view.buildPlainSelectionPages());
  const auto& rtl = *static_cast<const PageLine&>(*view.lookup->selectionPages[0]->elements[0]).block;
  assert(rtl.words == std::vector<std::string>({"שני", "אחד"}));
  assert(rtl.positions == std::vector<int16_t>({0, 4}));
  assert(rtl.ranges[0].start > rtl.ranges[1].start);
  view.lookup->selectionPages.clear();
  view.content = {};
  view.content.text = "one אבג דהו";
  assert(view.prepareDefinition(view.content) && view.buildPlainSelectionPages());
  const auto& mixed = *static_cast<const PageLine&>(*view.lookup->selectionPages[0]->elements[0]).block;
  assert(mixed.words == std::vector<std::string>({"one", "דהו", "אבג"}));
  assert(mixed.positions == std::vector<int16_t>({0, 4, 8}));
  assert(mixed.ranges[1].start > mixed.ranges[2].start);
  view.lookup->selectionPages.clear();
  HalMemory::available = 0;
  assert(!view.buildPlainSelectionPages());
  HalMemory::available = 1024 * 1024;
  dictionary.canRead = {};
  // Short Back restores one entry; long Back waits for release and cancels the entire flow.
  for (const unsigned long heldMs : {999ul, 1000ul, 2000ul}) {
    DictionaryDefinitionActivity backView;
    backView.lookup = std::make_unique<DictionaryDefinitionActivity::LookupState>(dictionary);
    backView.lookup->depth = 1;
    backView.lookup->history[0].query = "same";
    backView.content.text = dictionary.entries.at(20);
    assert(backView.prepareDefinition(backView.content));
    backView.mappedInput.heldMs = heldMs;
    const unsigned readsBeforeBack = dictionary.reads;
    backView.handleBack();
    assert(!backView.finished && backView.lookup->depth == 1 && dictionary.reads == readsBeforeBack);
    backView.mappedInput.released = true;
    backView.handleBack();
    if (heldMs < 1000) {
      assert(!backView.finished && backView.lookup->depth == 0);
    } else {
      assert(backView.finished && backView.result.isCancelled && dictionary.reads == readsBeforeBack);
      DictionaryDefinitionActivity parent, reader;
      parent.onDefinitionResult(backView.result);
      assert(parent.finished && parent.result.isCancelled);
      reader.onLookupResult(parent.result);
      assert(!reader.selectionOpened);
    }
  }
  // A non-dictionary viewer still closes normally, even after a long hold.
  DictionaryDefinitionActivity parent, reader;
  parent.mappedInput.released = true;
  parent.mappedInput.heldMs = 2000;
  parent.handleBack();
  assert(parent.finished && !parent.result.isCancelled);
  reader.onLookupResult(parent.result);
  assert(reader.selectionOpened);
  // Long Back also exits at the first definition, where there are no ancestors.
  DictionaryDefinitionActivity root;
  root.lookup = std::make_unique<DictionaryDefinitionActivity::LookupState>(dictionary);
  root.mappedInput.released = true;
  root.mappedInput.heldMs = 1000;
  root.handleBack();
  assert(root.finished && root.result.isCancelled);
  // Tap classification changes the native held-time override; Back uses its prior value.
  DictionaryDefinitionActivity simultaneous;
  simultaneous.lookup = std::make_unique<DictionaryDefinitionActivity::LookupState>(dictionary);
  simultaneous.mappedInput.released = true;
  simultaneous.mappedInput.heldMs = 1000;
  simultaneous.mappedInput.tap = true;
  simultaneous.handleBack();
  assert(simultaneous.finished && simultaneous.result.isCancelled);
  // Header long-press exits independently of text-selection settings; body long-press still selects.
  HeaderBackTapTarget::set(4, 4, 32, 32);
  const struct { int x, y; bool hold, tap; } targets[] = {
    {10, 10, true, true}, {0, 10, false, true}, {10, 0, false, true},
    {40, 10, false, true}, {10, 40, false, true}, {50, 0, false, false},
  };
  for (const auto& target : targets) {
    assert(HeaderBackTapTarget::contains(target.x, target.y) == target.tap);
  }
  for (const bool controlsEnabled : {false, true}) {
    SETTINGS.touchReaderControls = controlsEnabled;
    for (const auto& target : targets) {
      const bool onHeader = target.hold;
      DictionaryDefinitionActivity touchView;
      touchView.lookup = std::make_unique<DictionaryDefinitionActivity::LookupState>(dictionary);
      touchView.content.text = dictionary.entries.at(10);
      assert(touchView.prepareDefinition(touchView.content));
      touchView.mappedInput.longPress = true;
      touchView.mappedInput.touchX = target.x;
      touchView.mappedInput.touchY = target.y;
      const unsigned readsBeforeTouch = dictionary.reads;
      touchView.handleBack();
      assert(touchView.mappedInput.contactSuppressed && dictionary.reads == readsBeforeTouch);
      assert(touchView.finished == onHeader && touchView.result.isCancelled == onHeader);
      assert(bool(touchView.child) == (!onHeader && controlsEnabled));
      if (onHeader) {
        DictionaryDefinitionActivity parent, reader;
        parent.onDefinitionResult(touchView.result);
        reader.onLookupResult(parent.result);
        assert(!reader.selectionOpened);
      }
    }
  }
  for (const bool touch : {false, true}) {
    for (const bool cancelled : {false, true}) {
      for (const bool controlsEnabled : {false, true}) {
        SETTINGS.touchReaderControls = controlsEnabled;
        DictionaryDefinitionActivity lookupParent, bookReader;
        ActivityResult exitResult;
        exitResult.isCancelled = cancelled;
        lookupParent.onDefinitionResult(exitResult);
        bookReader.mappedInput.touch = touch;
        bookReader.onLookupResult(lookupParent.result);
        assert(bookReader.selectionOpened == (!touch && !cancelled));
      }
    }
  }
  assert(xp_recursive_dictionary_cases() == 13);
}
'''

# Drive the production Rust search against the same in-memory HAL as the dictionary oracle.
lookup_harness = r'''
#include <Logging.h>
#include <string_view>
#include <cassert>
#undef LOG_INF
static unsigned skippedEntries;
template<typename... Args> void logInfo(const char*, const char* format, Args&&...) {
  if (std::string_view(format) == "Definition does not fit; skipping entry") ++skippedEntries;
}
#define LOG_INF(...) logInfo(__VA_ARGS__)
#include <Dictionary.cpp>
#include <Direct.inc>

static std::string clean(std::string word) {
  size_t start = 0, end = 0;
  xp_dictionary_clean_bounds(reinterpret_cast<uint8_t*>(word.data()), word.size(), &start, &end);
  return word.substr(start, end - start);
}
static void be32(std::vector<uint8_t>& out, uint32_t n) {
  for (int shift = 24; shift >= 0; shift -= 8) out.push_back(n >> shift);
}
int main() {
  assert(clean("「言葉」") == "言葉");
  assert(clean("『《言葉》』") == "言葉");
  assert(clean("（言葉）") == "言葉");
  assert(clean("「」").empty());
  assert(clean("言「葉") == "言「葉");
  files["/dictionaries/Demo"].directory = true;
  const std::string base = "/dictionaries/Demo/test";
  auto& idx = files[base + ".idx"].bytes;
  auto& syn = files[base + ".syn"].bytes;
  auto& data = files[base + ".dict"].bytes;
  files[base + ".ifo"].bytes = {'x', '=', '1', '\n'};
  auto add = [&](std::string word, std::string field) {
    idx.insert(idx.end(), word.begin(), word.end());
    idx.push_back(0);
    be32(idx, data.size());
    be32(idx, field.size());
    data.insert(data.end(), field.begin(), field.end());
  };
  add("<fits>", std::string("mknown\0", 7));
  add("binary only", std::string("P\0\0\0\2qw", 7));
  add("expands", "m" + std::string(14998, '&') + '\0');
  add("oversized", std::string(65536, 'x'));
  for (unsigned ordinal : {3, 2, 1, 0}) {
    syn.insert(syn.end(), {'g','r','o','u','p',0});
    be32(syn, ordinal);
  }
  Dictionary dictionary;
  assert(dictionary.open("Demo") && dictionary.buildIndex());
  static unsigned searches;
  static std::vector<size_t> reads;
  observeSeek = [](const std::string& path, size_t offset) {
    if (path.ends_with(".idx")) ++searches;
    if (path.ends_with(".dict")) reads.push_back(offset);
  };
  DictionaryBuffer definition;
  memcpy(definition.resize(9), "unchanged", 9);
  std::string headword = "unchanged";
  for (const char* suffix : {"ing", "ed", "ies"}) {
    const std::string phrase = std::string(4096 - std::strlen(suffix), 'a') + suffix;
    auto result = Dictionary::LookupResult::Found;
    heapFree = heapMax = 12288;
    searches = 0;
    assert(!dictionary.lookup(phrase.c_str(), definition, headword, &result));
    assert(result == Dictionary::LookupResult::LowMemory && searches == 0);
    assert(definition.view() == "unchanged" && headword == "unchanged");
    heapFree = 65536; heapMax = 4096;
    assert(!dictionary.lookup(phrase.c_str(), definition, headword, &result));
    assert(result == Dictionary::LookupResult::LowMemory && searches == 0);
    heapFree = heapMax = 65536;
    assert(!dictionary.lookup(phrase.c_str(), definition, headword, &result));
    assert(result == Dictionary::LookupResult::NotFound && searches > 1);
  }

  auto result = Dictionary::LookupResult::NotFound;
  assert(dictionary.lookup("group", definition, headword, &result));
  assert(result == Dictionary::LookupResult::Found);
  assert((reads == std::vector<size_t>{14, 7, 0}));
  assert(skippedEntries == 1);
  assert(definition.view() == "<h2>&lt;fits&gt;</h2><pre>known</pre>");
}
'''

# Reuse complete physical tables, actual entry/render, native borrowed-result producer,
# and App child ownership checks. No policy hooks or direct Dictionary intent seed.
owner_source = app_result_source(ROOT, ROOT / "test/reader_lifecycle")
assert owner_source.count('int main(') == 1
owner_source = owner_source.split('int main(', 1)[0]
owner_source += '\n#define XP_RECURSIVE_DICTIONARY_OWNER 1\n' + reader_owner
owner_sources = [
    ROOT / 'test/reader_lifecycle/test_app_results.py',
    ROOT / 'test/reader_lifecycle/app_owned_epub.cpp',
    ROOT / 'test/reader_lifecycle/physical_defaults.h',
    ROOT / 'test/reader_lifecycle/app_results_main.inc',
    ROOT / 'test/reader_lifecycle/app_results_physical.inc',
    ROOT / 'test/ui_runtime/app_leaves.h',
    ROOT / 'src/activities/ActivityManager.cpp',
    ROOT / 'src/activities/ActivityResult.h',
    ROOT / 'src/activities/ActivityResultView.h',
    ROOT / 'rust/crates/xp-ffi/src/app/epub/child.rs',
    ROOT / 'rust/crates/xp-ffi/src/app/epub/child_result.rs',
    ROOT / 'src/activities/reader/RustReaderLookup.cpp',
    ROOT / "src/activities/reader/RustEpubResources.cpp",
    parent_adapter, Path(__file__),
]
owner_hashes = {str(p): hashlib.sha256(p.read_bytes()).hexdigest() for p in owner_sources}

harness = harness.replace('#include "activities/reader/DefinitionQuery.h"', definition_text("src/activities/reader/DefinitionQuery.h").replace("#pragma once", ""))

harness = harness.replace('bool DictionaryDefinitionActivity::prepareDefinition',
                          plain_scratch + '\nbool DictionaryDefinitionActivity::prepareDefinition', 1)
with tempfile.TemporaryDirectory() as directory:
    path = Path(directory)
    (path / "navigation.cpp").write_text(harness)
    (path / "owner.cpp").write_text(owner_source)
    # Keep the original widget's strict warning flags; the reused App fixture uses
    # its established independent translation-unit flags and complete physical table.
    subprocess.run([
        "c++", "-std=c++20", "-DXP_APP_TEST", "-DXP_SD_FONT_CATALOG", '-I', str(ROOT / 'test/sdfont_legacy/abi'), "-UNDEBUG", "-O0", "-DXP_FFI_HOST_FAULT_INJECTION",
        "-fsanitize=address,undefined", "-fno-sanitize-recover=all",
        "-I", str(ROOT / "test/reader_lifecycle"), "-I", str(ROOT / "test/ui_runtime"),
        "-I", str(ROOT / "src/activities"), "-I", str(ROOT / "rust/crates/xp-ffi/include"),
        "-c", str(path / "owner.cpp"), "-o", str(path / "owner.o"),
    ], check=True)
    subprocess.run([
        "c++", "-std=c++20", "-Wall", "-Wextra", "-Werror",
        "-UNDEBUG", "-DXP_FFI_HOST_FAULT_INJECTION", "-fsanitize=address,undefined", "-fno-sanitize-recover=all",
        "-I", str(ROOT / "src"), "-I", str(ROOT / "lib/Memory"),
        "-I", str(ADAPTER), "-I", str(ROOT / "test/reader_lifecycle"),
        "-I", str(ROOT / "lib/MiniBidi"), "-I", str(ROOT / "lib/Utf8"),
        "-I", str(ROOT / "test/minibidi_arabic/stubs"),
        str(path / "navigation.cpp"), str(path / "owner.o"),
        str(ROOT / "lib/MiniBidi/RustBidi.cpp"), str(ROOT / "lib/Utf8/Utf8.cpp"), *rust_link_flags(),
        "-o", str(path / "navigation"),
    ], check=True)
    subprocess.run([str(path / "navigation")], check=True)
    (path / "lookup.cpp").write_text(lookup_harness)
    subprocess.run(["c++", "-std=c++20", "-Wall", "-Wextra", "-Werror",
                    "-I", str(ROOT / "test/dictionary_engine/stubs"), "-I", str(ROOT / "lib/Utf8"),
                    str(ROOT / "src/util/DictionaryRegistry.cpp"), str(ROOT / "src/util/DictZip.cpp"),
                    "-I", str(ROOT / "src/util"), "-I", str(ROOT / "test/dictionary_engine"), str(path / "lookup.cpp"),
                    str(ROOT / "lib/Utf8/Utf8.cpp"), str(ROOT / "lib/Epub/Epub/CjkBreaks.cpp"), *rust_link_flags(),
                    "-o", str(path / "lookup")], check=True)
    subprocess.run([str(path / "lookup")], check=True)
assert all(hashlib.sha256(Path(p).read_bytes()).hexdigest() == digest for p, digest in owner_hashes.items())
print(json.dumps({'owner_source_sha256': owner_hashes,
                  'generated_owner_sha256': hashlib.sha256(owner_source.encode()).hexdigest(),
                  'widget_cases': 'unchanged', 'app_dictionary_return_cases': 13,
                  'sequence': 'real entry/render -> Selection -> successful Lookup -> Dictionary -> original viewer result',
                  'policy_hooks': 0, 'intent_seeds': 0,
                  'limits': 'synthetic physical Section/Page and native children; no device or dictionary storage integration'}))
print("Recursive dictionary navigation checks passed")
