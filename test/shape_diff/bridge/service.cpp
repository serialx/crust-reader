// The C++ ComplexShaper for tests/service.rs: a font in memory and a text in, tokens out.

#include <Arduino.h>
#include <ComplexShaper.h>
#include <Logging.h>
#include <OtFace.h>
#include <OtTable.h>

#include <cstring>
#include <string>

namespace {

struct Font {
  const uint8_t* bytes;
  uint32_t length;
};

// Whether flash holds a copy of the layout fonts. Else they are loaded into the heap.
bool flash = false;

bool loadWhole(void* ctx, ComplexShaper::Blob* out) {
  const auto& font = *static_cast<const Font*>(ctx);
  if (flash) {
    *out = {font.bytes, font.length, [](void*) {}};
    return true;
  }
  auto* data = static_cast<uint8_t*>(ComplexShaper::allocate(font.length));
  if (!data) return false;
  std::memcpy(data, font.bytes, font.length);
  *out = {data, font.length, nullptr};
  return true;
}

// loadTable of src/FontShaping.cpp, for a file that is in memory.
uint8_t* loadTable(void* ctx, const uint32_t tag, uint32_t* length) {
  const auto& font = *static_cast<const Font*>(ctx);
  const ot::Table file(font.bytes, font.length);
  if (font.length < 12) return nullptr;
  uint32_t base = 0;
  if (file.u32(0) == ot::tag("ttcf")) {
    base = file.u32(12);
    if (base > font.length || font.length - base < 12) return nullptr;
  }
  const auto count = file.u16(base + 4);
  if (count > 256 || count > (font.length - base - 12) / 16) return nullptr;
  for (unsigned i = 0; i < count; ++i) {
    const uint32_t entry = base + 12 + i * 16;
    if (file.u32(entry) != tag) continue;
    const uint32_t offset = file.u32(entry + 8);
    const uint32_t size = file.u32(entry + 12);
    if (!size || size > ComplexShaper::memoryStats().budget) return nullptr;
    auto* table = static_cast<uint8_t*>(ComplexShaper::allocate(size));
    if (!table) return nullptr;
    if (offset > font.length || size > font.length - offset) {
      ComplexShaper::deallocate(table);
      return nullptr;
    }
    std::memcpy(table, font.bytes + offset, size);
    *length = size;
    return table;
  }
  return nullptr;
}

struct Service {
  Font font;
  ComplexShaper shaper;
  std::string out;
};

}  // namespace

extern "C" {

// key 0: the tables of a TTF or OTF file. Else a layout font with that key.
Service* service_new(const uint8_t* bytes, const uint32_t length, const uint32_t key, const uint32_t scale) {
  logLines.clear();
  auto* service = new Service{{bytes, length}, {}, {}};
  if (key) {
    service->shaper.setBlobSource(loadWhole, &service->font, key);
  } else {
    service->shaper.setTableSource(loadTable, &service->font);
  }
  service->shaper.setScale(scale);
  return service;
}
void service_free(Service* service) { delete service; }

// The tokens, valid until the next call, or nullptr: not shaped.
const char* service_shape(Service* service, const char* text, size_t* length) {
  if (!service->shaper.shape(text, service->out)) return nullptr;
  *length = service->out.size();
  return service->out.data();
}
void service_language(const char* bcp47) { ComplexShaper::setDocumentLanguage(bcp47); }
void service_memo(const bool begin) { begin ? ComplexShaper::beginMemo() : ComplexShaper::endMemo(); }
void service_budget(const size_t bytes) { ComplexShaper::setMemoryBudget(bytes); }
void service_flash(const bool holds) { flash = holds; }
void service_heap(const uint32_t free, const uint32_t largest) {
  ESP.freeHeap = free;
  ESP.largestBlock = largest;
}
void service_clock(const uint32_t millis) { hostMillis = millis; }
// Runs shaped and runs reused.
void service_counts(uint32_t* out) {
  const auto stats = ComplexShaper::memoryStats();
  out[0] = stats.shapedRuns;
  out[1] = stats.reusedRuns;
}
bool service_break_allowed(const uint32_t previous, const uint32_t current) {
  return indic::syllableBreakAllowed(previous, current);
}
int service_script(const uint32_t cp) {
  const auto* script = indic::scriptOf(cp);
  return script ? static_cast<int>(indic::indexOf(*script)) : -1;
}

}  // extern "C"
