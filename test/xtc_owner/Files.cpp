#include <HalStorage.h>
#include <Xtc.h>

#include <array>
#include <fstream>
#include <iterator>
#include <string_view>

#include "../xtc_diff/reference/XtcParser.h"

namespace {
// Frozen from XtcPhysical.cpp at 7f1cb9ca5, with a string_view for the cache.
bool progress(std::string_view cache, uint32_t* page) {
  HalFile file;
  const auto path = std::string(cache) + "/progress.bin";
  uint8_t bytes[4];
  if (!Storage.openFileForRead("XTC", path, file) || file.read(bytes, 4) != 4) return false;
  *page = uint32_t(bytes[0]) | uint32_t(bytes[1]) << 8 | uint32_t(bytes[2]) << 16 | uint32_t(bytes[3]) << 24;
  return true;
}

template <class Parser>
void readPage(std::string_view fault) {
  Parser parser;
  if (int(parser.open("book.xtc")) != 0) std::abort();
  std::array<uint8_t, 64> bytes;
  bytes.fill(0xee);
  // First access after open reopens the parser, then seeks to the entry.
  if (fault == "seek") booktest::fail = booktest::calls + 2;
  const size_t count = parser.loadPage(fault == "missing" ? 3 : 2, bytes.data(), bytes.size());
  std::printf("result %zu %d ", count, int(parser.getLastError()));
  for (auto byte : bytes) std::printf("%02x", byte);
  std::puts("");
}
}  // namespace

int main(int argc, char** argv) {
  if (argc != 4) return 2;
  const std::string_view fault(argv[2]);
  std::ifstream file(argv[1], std::ios::binary);
  const std::vector<uint8_t> bytes{std::istreambuf_iterator<char>(file), {}};
  if (fault == "dirty") {
    booktest::files["/cache/progress.bin"] = bytes;
    uint32_t page = 0;
    const bool loaded = progress("/cache", &page);
    std::printf("progress %d %u\n", loaded, page);
    return 0;
  }
  booktest::files["book.xtc"] = bytes;
  const bool planted = std::string_view(argv[3]) == "planted";
  if (fault == "retry") {
    Xtc book("book.xtc", "/cache");
    if (!book.load()) return 3;
    booktest::fail = booktest::calls + 13;  // First cover output open.
    if (book.generateCoverBmp() || booktest::files.contains(book.getCoverBmpPath())) return 4;
    if (!book.generateCoverBmp()) return 5;
    if (planted) booktest::files.at(book.getCoverBmpPath()).at(0) ^= 1;
    std::printf("cover ");
    for (auto byte : booktest::files.at(book.getCoverBmpPath())) std::printf("%02x", byte);
    std::puts("");
    return 0;
  }
  if (planted && fault == "truncated") booktest::files["book.xtc"].push_back(0);
  if (std::string_view(argv[3]) == "native")
    readPage<reference_xtc::XtcParser>(fault);
  else
    // A wrong page index, a lost seek failure, or a lost short read.
    readPage<xtc::XtcParser>(planted ? "intact" : fault);
}
