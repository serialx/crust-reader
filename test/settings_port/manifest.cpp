#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <memory>
#include <vector>

static bool refuse;
template <class T>
auto makeUniqueNoThrow(size_t n) {
  return refuse ? std::unique_ptr<T>() : std::make_unique<T>(n);
}

struct HalFile {
  std::vector<uint8_t> data;
  size_t pos = 0;
  int fault = 0;
  size_t size() const { return data.size(); }
  size_t position() const { return pos; }
  bool seek(size_t offset) {
    printf("S%zu ", offset);
    if (fault == 1) return false;
    pos = offset;
    return true;
  }
  int read(uint8_t* dst, size_t n) {
    printf("R%zu ", n);
    if (fault == 2 && n) --n;
    if (pos > data.size() || n > data.size() - pos) std::abort();
    memcpy(dst, data.data() + pos, n);
    pos += n;
    return static_cast<int>(n);
  }
};

#include "FontManifestReader.h.txt"

int main() {
  HalFile file;
  size_t size, offset, len;
  unsigned byte;
  if (scanf("%zu", &size) != 1) return 1;
  while (file.data.size() < size && scanf("%u", &byte) == 1) file.data.push_back(byte);
  std::unique_ptr<FontManifestReader> reader;
  uint8_t output[600];
  while (scanf("%zu%zu%d", &offset, &len, &file.fault) == 3) {
    if (file.fault < 0) {
      refuse = file.fault == -2;
      reader = std::make_unique<FontManifestReader>(file);
      continue;
    }
    const auto& source = reader->source();
    const bool ok = source.read(source.ctx, offset, output, len);
    putchar(ok ? 'Y' : 'N');
    if (ok) fwrite(output, 1, len, stdout);
    putchar('\n');
  }
}
