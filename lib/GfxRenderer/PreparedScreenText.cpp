#include "PreparedScreenText.h"

#include <Logging.h>
#include <Memory.h>

#include "PreparedGfxTarget.h"

#if defined(XP_APP_TEST) || XP_UI_PREPARED_TEXT

using Phase = XpPreparedCursor::Phase;
using Row = XpPreparedCursor::Row;
using Streams = XpPreparedCursor::Streams;

namespace {
// Typed SDK storage only. Rust chooses every position in the two streams.
// Additional blocks release from front to back, the inline block last.
template <typename T>
struct Blocks {
  struct Block {
    T values[8]{};
    Block* next = nullptr;
  };
  Block first;
  Block* block = &first;

  ~Blocks() {
    while (first.next) {
      Block* next = first.next->next;
      delete first.next;
      first.next = next;
    }
  }

  T* at(size_t index, bool prepare) {
    if (index == SIZE_MAX) return nullptr;
    const size_t slot = index % 8;
    if (!index) {
      block = &first;
    } else if (!slot) {
      if (prepare) {
        block->next = makeUniqueNoThrow<Block>().release();
        if (!block->next) return nullptr;
      }
      block = block->next;
    }
    return &block->values[slot];
  }
};
}  // namespace

struct PreparedScreenText::Layout : Streams {
  Blocks<PreparedUiLabel> labels;
  Blocks<Metric> metrics;
};

PreparedScreenText::Layout* PreparedScreenText::layout() const { return static_cast<Layout*>(cursor.streams); }

PreparedScreenText::PreparedScreenText(const GfxRenderer& renderer)
    : owner(&renderer), previous(renderer.preparedText) {
  renderer.preparedText = nullptr;
}

PreparedScreenText::~PreparedScreenText() {
  owner->preparedText = previous;
  delete layout();
}

void PreparedScreenText::beginPreparation() {
  owner->preparedText = this;
  cursor.phase = Phase::Preparing;
  delete layout();
  auto* storage = makeUniqueNoThrow<Layout>().release();
  cursor.streams = storage;
  if (!storage) cursor.phase = Phase::Failed;
}

bool PreparedScreenText::prepareFlashPaint() {
  if (cursor.phase != Phase::Ready) return false;
  auto* block = &layout()->labels.first;
  for (size_t i = 0; i < cursor.streams->labels.len; ++i) {
    if (i && i % 8 == 0) block = block->next;
    if (!block->values[i % 8].prepareFlashPaint(*owner)) return false;
  }
  return true;
}

bool PreparedScreenText::beginBand() {
  if (cursor.phase != Phase::Ready) return false;
  owner->preparedText = this;
  cursor.phase = Phase::Replaying;
  cursor.streams->labels.offset = cursor.streams->metrics.offset = 0;
  return true;
}

bool PreparedScreenText::finishPass() {
  owner->preparedText = nullptr;
  return xp_prepared_take(state(), Row::End) != SIZE_MAX;
}

#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !defined(XP_APP_TEST)) || defined(RETAINED_GLYPHS)
extern GfxRenderer renderer;

extern "C" XpPreparedCursor* xp_native_prepared_open(uintptr_t* storage) {
  static_assert(sizeof(PreparedScreenText) == 4 * sizeof(uintptr_t));
  static_assert(alignof(PreparedScreenText) == alignof(uintptr_t));
  auto* frame =
      storage ? new (storage) PreparedScreenText(renderer) : makeUniqueNoThrow<PreparedScreenText>(renderer).release();
  if (!frame) return nullptr;
  frame->beginPreparation();
  return frame->state();
}

extern "C" void xp_native_prepared_close(XpPreparedCursor* cursor, bool owned) {
  auto* frame = PreparedScreenText::from(cursor);
  if (owned)
    delete frame;
  else
    frame->~PreparedScreenText();
}
#endif

#if XP_UI_PREPARED_TEXT
extern "C" XpPreparedCursor* xp_native_prepared_current(const GfxRenderer* renderer) {
  auto* frame = PreparedScreenText::current(*renderer);
  return frame ? frame->state() : nullptr;
}

extern "C" bool xp_native_prepared_lines(XpPreparedCursor* frame, size_t index, PreparedScreenText::Lines* out) {
  return PreparedScreenText::from(frame)->lines(index, out);
}

bool PreparedScreenText::lines(size_t index, Lines* out) {
  static_assert(sizeof(PreparedUiLabel::Position) == 16);
  const bool prepare = cursor.phase == Phase::Preparing;
  auto* label = layout()->labels.at(index, prepare);
  if (!label) return false;
  if (prepare) {
    label->font = out->font;
    label->style = static_cast<EpdFontFamily::Style>(out->style);
    label->black = out->black;
  }
  *out = {
      label,       label->positions.get(), label->bytes, &label->count, label->font, static_cast<uint8_t>(label->style),
      label->black};
  return true;
}

extern "C" bool xp_native_prepared_reserve(PreparedScreenText::Lines* out, size_t capacity, size_t lines) {
  return PreparedScreenText::reserve(out, capacity, lines);
}

bool PreparedScreenText::reserve(Lines* out, size_t capacity, size_t lines) {
  if (!out->slot->allocateLines(capacity, lines)) return false;
  out->positions = out->slot->positions.get();
  out->bytes = out->slot->bytes;
  return true;
}
#endif

bool PreparedScreenText::replayNext(const GfxRenderer& renderer) {
  if (!replaying(renderer)) return false;
  renderer.preparedText->next();
  return true;
}

bool PreparedScreenText::replaying(const GfxRenderer& renderer) {
  return renderer.preparedText && renderer.preparedText->cursor.phase == Phase::Replaying;
}

bool PreparedScreenText::preparingOrReplaying(const GfxRenderer& renderer) { return renderer.preparedText != nullptr; }

bool PreparedScreenText::native(const GfxRenderer& renderer, int font, const char* text, int limit,
                                const PreparedUiLabel::NativeBox& box) {
  if (!preparingOrReplaying(renderer)) return false;
  auto& frame = *renderer.preparedText;
  if (auto* label = frame.next(); label && !label->prepareNative(renderer, font, text, limit, box))
    frame.cursor.phase = Phase::Failed;
  return true;
}

void PreparedScreenText::plain(int font, int x, int y, const char* text, bool black, EpdFontFamily::Style style,
                               bool rotated) {
  if (auto* label = next(); label && !label->preparePlain(*owner, font, x, y, text, black, style, rotated))
    cursor.phase = Phase::Failed;
}

bool PreparedScreenText::paint(const GfxRenderer& renderer, const XpUiCommand& command, const char* text,
                               bool clockwise) {
  if (!preparingOrReplaying(renderer)) return false;
  auto& frame = *renderer.preparedText;
  if (auto* label = frame.next(); label && !label->prepare(renderer, command, text, clockwise))
    frame.cursor.phase = Phase::Failed;
  return true;
}

PreparedUiLabel* PreparedScreenText::next() {
  const auto index = xp_prepared_take(state(), Row::Label);
  if (index == SIZE_MAX) return nullptr;
  auto* label = layout()->labels.at(index, cursor.phase == Phase::Preparing);
  if (!label) {
    cursor.phase = Phase::Failed;
    return nullptr;
  }
  if (cursor.phase == Phase::Replaying) {
    label->draw(*owner);
    return nullptr;
  }
  return label;
}

PreparedScreenText::Metric* PreparedScreenText::widgetMetric(const GfxRenderer& renderer, MetricKind kind,
                                                             bool& measure) {
  auto* frame = renderer.preparedText;
  measure = frame && frame->cursor.phase == Phase::Preparing;
  if (!frame) return nullptr;
  const auto index = xp_prepared_take(frame->state(), Row::Metric);
  if (index == SIZE_MAX) return nullptr;
  auto* metric = frame->layout()->metrics.at(index, measure);
  if (!metric || (!measure && metric->kind != kind)) {
    frame->cursor.phase = Phase::Failed;
    return nullptr;
  }
  if (measure) metric->kind = kind;
  return metric;
}
#endif
