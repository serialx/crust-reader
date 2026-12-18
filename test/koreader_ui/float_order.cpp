#include <xp_ui_koreader.h>

#include <algorithm>
#include <cassert>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <string_view>
static_assert(sizeof(XpKoState) == 12 && sizeof(XpKoOptions) == 12);
static_assert(offsetof(XpKoOptions, local_percentage) == 0 && offsetof(XpKoOptions, smart) == 4);
static void* record(void* context, const XpSyncRich* rich, const XpSyncSpan* filename) {
  assert(filename && rich);
  assert(std::string_view(reinterpret_cast<const char*>(filename->data), filename->len) == "é中.epub");
  assert(rich->spine == 65535 && rich->page == 2 && rich->pages == 1);
  assert(rich->has_paragraph && rich->paragraph == 9);
  *static_cast<uint32_t*>(context) = rich->pct;
  return nullptr;
}
int main() {
  uint32_t seed = 1;
  for (unsigned i = 0; i < 100000; ++i) {
    seed = seed * 1664525u + 1013904223u;
    float value;
    std::memcpy(&value, &seed, sizeof(value));
    if (!std::isfinite(value)) continue;
    float pct = value;
    if (pct < 0.0f) pct = 0.0f;
    if (pct > 1.0f) pct = 1.0f;
    const auto expected = static_cast<uint32_t>(pct * 1000000.0f + 0.5f);
    uint32_t actual = UINT32_MAX;
    XpKoServices services{&actual, nullptr};
    static constexpr char path[] = "/folder/é中.epub";
    const XpKoUpload upload{
        {reinterpret_cast<const uint8_t*>(path), sizeof(path) - 1}, -1,          65538, 0, 9, 1, record,
        [](void*, const XpKoMetadata*) {std::abort(); },           [](void*) {}};
    XpKoOptions options{};
    options.local_percentage = value;
    options.rich = options.metadata = options.extended = 1;
    xp_ui_koreader_upload(&options, &services, &upload);
    assert(actual == expected);
  }
}
