// Compiled once with the pinned C++ and once with the Rust reader.
#include <chrono>
#include <cstdlib>

#include <Print.h>

namespace {
constexpr uint8_t GUARD = 0xa7;

struct Watch {
  Watch() { trace.watching = true; }
  ~Watch() { trace.watching = false; }
};

struct Buffer {
  std::vector<uint8_t> bytes;
  explicit Buffer(size_t size) : bytes(size + 32, GUARD) {}
  uint8_t* data() { return bytes.data() + 16; }
  void put() {
    for (size_t i = 0; i < 16; ++i)
      if (bytes[i] != GUARD || bytes[bytes.size() - 1 - i] != GUARD) std::abort();
    uint64_t hash = 1469598103934665603u;
    for (const auto byte : bytes) hash = (hash ^ byte) * 1099511628211u;
    trace.put(static_cast<int64_t>(hash));
  }
};

void run(const Case& c) {
  HalFile file;
  auto* bitmap = new DIFF_BITMAP(file, c.dithering, c.original);
  bool good = false;
  for (const auto& step : c.steps) {
    if (step.kind != Step::Parse && !good) continue;
    trace.put('#');
    Watch watch;
    switch (step.kind) {
      case Step::Parse: {
        const auto result = bitmap->parseHeaders();
        trace.put(static_cast<int>(result));
        good = result == BmpReaderError::Ok;
        if (!good) break;
        for (const int value : {bitmap->getWidth(), bitmap->getHeight(), bitmap->getRowBytes(), int(bitmap->getBpp()),
                                int(bitmap->isTopDown()), int(bitmap->hasNativePalette()), int(bitmap->is1Bit()),
                                int(bitmap->hasGreyscale())})
          trace.put(value);
        break;
      }
      case Step::Next: {
        trace.watching = false;
        Buffer packed((bitmap->getWidth() + 3) / 4), row(bitmap->getRowBytes());
        trace.watching = true;
        const auto result = bitmap->readNextRow(packed.data(), row.data());
        trace.put(static_cast<int>(result));
        if (result != BmpReaderError::Ok) break;
        packed.put();
        row.put();
        break;
      }
      case Step::Rewind:
        trace.put(static_cast<int>(bitmap->rewindToData()));
        break;
      case Step::SeekRow:
        trace.put(bitmap->seekUnditheredRow(step.value));
        break;
      case Step::Gray: {
        trace.watching = false;
        Buffer gray(bitmap->getWidth()), row(bitmap->getRowBytes());
        trace.watching = true;
        const auto result = bitmap->readRowGray(step.value, gray.data(), row.data());
        trace.put(static_cast<int>(result));
        if (result == BmpReaderError::Ok) gray.put();
        break;
      }
      case Step::Dither:
        trace.put(static_cast<int>(bitmap->setDithering(step.value != 0)));
        break;
      case Step::Complete:
        trace.put(bitmap->hasCompletePixelData());
        break;
    }
  }
  delete bitmap;
}

bool convert(HalFile&, Print&, bool crop, bool original);

// The parent writes the header byte by byte, so only complete output is compared.
struct Output final : Print {
  std::vector<uint8_t> bytes;
  size_t write(uint8_t value) override { return write(&value, 1); }
  size_t write(const uint8_t* data, size_t count) override {
    if (bytes.size() + count > static_cast<size_t>(trace.outputLimit)) return 0;
    const bool watching = trace.watching;
    trace.watching = false;
    bytes.insert(bytes.end(), data, data + count);
    trace.watching = watching;
    return count;
  }
};

bool convertCase(const Case& c, bool crop, bool keep, std::vector<uint8_t>& bytes) {
  HalFile file;
  Output out;
  trace.watching = true;
  const bool good = convert(file, out, crop, c.original);
  trace.watching = false;
  trace.put(good);
  if (good || keep) bytes = std::move(out.bytes);
  return good;
}

double speed(const std::vector<uint8_t>& bytes, bool dithering, int repeats) {
  trace = {};
  trace.bytes = &bytes;
  HalFile file;
  DIFF_BITMAP bitmap(file, dithering);
  if (bitmap.parseHeaders() != BmpReaderError::Ok) std::abort();
  std::vector<uint8_t> packed((bitmap.getWidth() + 3) / 4), row(bitmap.getRowBytes());
  double best = 1e9;
  for (int i = 0; i < repeats; ++i) {
    trace.entries.clear();
    if (bitmap.rewindToData() != BmpReaderError::Ok) std::abort();
    const auto start = std::chrono::steady_clock::now();
    for (int y = 0; y < bitmap.getHeight(); ++y)
      if (bitmap.readNextRow(packed.data(), row.data()) != BmpReaderError::Ok) std::abort();
    best = std::min(best, std::chrono::duration<double>(std::chrono::steady_clock::now() - start).count());
  }
  return bitmap.getHeight() / best;
}
}  // namespace
