#include "PreparedScreenText.h"

#include <Logging.h>
#include <Memory.h>

#include "PreparedGfxTarget.h"

#if defined(XP_APP_TEST) || XP_UI_PREPARED_TEXT

namespace {
// A frozen pass consumes the same ordered SDK queries and labels in every strip.
// The first block lives in Layout. Additional blocks are allocated only during preparation.
template <typename T, size_t N>
class Sequence {
  struct Block {
    T values[N]{};
    Block* next = nullptr;
  };
  Block first;
  Block* block = &first;
  size_t size = 0;
  size_t cursor = 0;

 public:
  ~Sequence() {
    while (first.next) {
      Block* next = first.next->next;
      delete first.next;
      first.next = next;
    }
  }
  T* append() {
    const size_t slot = size % N;
    if (size && !slot) {
      block->next = makeUniqueNoThrow<Block>().release();
      if (!block->next) return nullptr;
      block = block->next;
    }
    ++size;
    return &block->values[slot];
  }
  template <class Check>
  bool every(Check check) {
    Block* current = &first;
    for (size_t i = 0; i < size; ++i) {
      if (i && i % N == 0) current = current->next;
      if (!check(current->values[i % N])) return false;
    }
    return true;
  }

  void rewind() {
    cursor = 0;
    block = &first;
  }
  bool complete() const { return cursor == size; }
  T* take() {
    if (complete()) return nullptr;
    const size_t slot = cursor++ % N;
    T* item = &block->values[slot];
    if (slot + 1 == N) block = block->next;
    return item;
  }
};
}  // namespace

struct PreparedScreenText::Layout {
  Sequence<PreparedUiLabel, 8> labels;
  Sequence<Metric, 8> metrics;
};

PreparedScreenText::PreparedScreenText(const GfxRenderer& renderer)
    : renderer(renderer), previous(renderer.preparedText) {
  renderer.preparedText = nullptr;
}

PreparedScreenText::~PreparedScreenText() { renderer.preparedText = previous; }

void PreparedScreenText::beginPreparation() {
  renderer.preparedText = this;
  phase = Phase::Preparing;
  layout = makeUniqueNoThrow<Layout>();
  if (!layout) phase = Phase::Failed;
}

bool PreparedScreenText::prepareFlashPaint() {
  return phase == Phase::Ready &&
         layout->labels.every([this](PreparedUiLabel& label) { return label.prepareFlashPaint(renderer); });
}

bool PreparedScreenText::beginBand() {
  if (phase != Phase::Ready) return false;
  renderer.preparedText = this;
  phase = Phase::Replaying;
  layout->labels.rewind();
  layout->metrics.rewind();
  return true;
}

bool PreparedScreenText::finishPass() {
  renderer.preparedText = nullptr;
  if (phase == Phase::Preparing || phase == Phase::Replaying) {
    const bool complete = phase == Phase::Preparing || (layout->labels.complete() && layout->metrics.complete());
    phase = complete ? Phase::Ready : Phase::Failed;
    return complete;
  }
  phase = Phase::Failed;
  return false;
}

#if XP_UI_PREPARED_TEXT
bool PreparedScreenText::borrow(const GfxRenderer* renderer, Lines* out) {
  static_assert(sizeof(PreparedUiLabel::Position) == 16);
  auto& frame = *renderer->preparedText;
  if (frame.phase == Phase::Failed) return false;
  const bool replay = frame.phase == Phase::Replaying;
  auto* label = replay ? frame.layout->labels.take() : frame.layout->labels.append();
  if (!label) {
    frame.phase = Phase::Failed;
    return false;
  }
  if (!replay) {
    label->font = out->font;
    label->style = static_cast<EpdFontFamily::Style>(out->style);
    label->black = out->black;
  }
  *out = {
      label,       label->positions.get(), label->bytes, &label->count, label->font, static_cast<uint8_t>(label->style),
      label->black};
  return true;
}

bool PreparedScreenText::reserve(const GfxRenderer* renderer, Lines* out, size_t capacity, size_t lines) {
  // A zero request marks failed bidi preflight. The whole pass must fall back.
  if (!lines || !out->slot->allocateLines(capacity, lines)) {
    renderer->preparedText->phase = Phase::Failed;
    return false;
  }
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
  return renderer.preparedText && renderer.preparedText->phase == Phase::Replaying;
}

bool PreparedScreenText::preparingOrReplaying(const GfxRenderer& renderer) { return renderer.preparedText != nullptr; }

bool PreparedScreenText::native(const GfxRenderer& renderer, int font, const char* text, int limit,
                                const PreparedUiLabel::NativeBox& box) {
  if (!preparingOrReplaying(renderer)) return false;
  auto& frame = *renderer.preparedText;
  if (auto* label = frame.next(); label && !label->prepareNative(renderer, font, text, limit, box))
    frame.phase = Phase::Failed;
  return true;
}

void PreparedScreenText::plain(int font, int x, int y, const char* text, bool black, EpdFontFamily::Style style,
                               bool rotated) {
  if (auto* label = next(); label && !label->preparePlain(renderer, font, x, y, text, black, style, rotated))
    phase = Phase::Failed;
}

bool PreparedScreenText::paint(const GfxRenderer& renderer, const XpUiCommand& command, const char* text,
                               bool clockwise) {
  if (!preparingOrReplaying(renderer)) return false;
  auto& frame = *renderer.preparedText;
  if (auto* label = frame.next(); label && !label->prepare(renderer, command, text, clockwise))
    frame.phase = Phase::Failed;
  return true;
}

PreparedUiLabel* PreparedScreenText::next() {
  if (phase == Phase::Failed) return nullptr;
  if (phase == Phase::Replaying) {
    if (auto* label = layout->labels.take())
      label->draw(renderer);
    else
      phase = Phase::Failed;
    return nullptr;
  }

  auto* label = layout->labels.append();
  if (!label) phase = Phase::Failed;
  return label;
}

PreparedScreenText::Metric* PreparedScreenText::widgetMetric(const GfxRenderer& renderer, MetricKind kind,
                                                             bool& measure) {
  auto* frame = renderer.preparedText;
  measure = frame && frame->phase == Phase::Preparing;
  if (!frame || frame->phase == Phase::Failed) return nullptr;
  auto& metrics = frame->layout->metrics;
  auto* metric = measure ? metrics.append() : metrics.take();
  if (!metric || (!measure && metric->kind != kind)) {
    frame->phase = Phase::Failed;
    return nullptr;
  }
  if (measure) metric->kind = kind;
  return metric;
}
#endif
