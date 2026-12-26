#include <array>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>

#include "FsHelpers.h"

namespace FsHelpers {
#include "../files1/directory.inc"
}  // namespace FsHelpers

namespace {
void writeBytes(std::string_view value) {
  if (value.size() >= 256) std::abort();
  std::putchar(static_cast<unsigned char>(value.size()));
  std::fwrite(value.data(), 1, value.size(), stdout);
}
}  // namespace

int main() {
  using namespace FsHelpers;
  std::vector<std::string> names{"",           ".",          "..",         "...",    ".dot",      "/",
                                 "a//.././b/", "/../../etc", "a/b\\c.d.e", "%",      "%F",        "%2f%00%FF",
                                 "%g1%1g",     "2",          "10",         "02",     "000",       "0",
                                 "a/",         "A",          "book.001",   "BOOK.1", "book.0010", std::string(200, '9'),
                                 "가나다",     "a📚"};
  for (auto ext : {".EpUb", ".TxT", ".mD", ".XtC", ".xtCH", ".jpg", ".JpEg", ".BmP", ".PNG", ".gif", ".txt.bak"})
    names.emplace_back(std::string("a") + ext);
  const auto seeds = names.size();
  std::putchar(seeds - 1);
  for (unsigned i = 0; i < 256; ++i) {
    names.emplace_back(std::string("a") + char(i) + ".TxT");
    names.emplace_back(std::string("%") + char(i) + "f/a/../");
    names.emplace_back(std::string("a") + char(i) + "\x80\x80");
  }
  for (const auto& name : names) {
    const std::string_view path(name);
    writeBytes(name);
    writeBytes(decodeUriEscapes(name));
    writeBytes(normalisePath(name));
    writeBytes(extractFolderPath(name));
    writeBytes(getFileNameWithoutExtension(path));
    for (bool flag : {isSafePathComponent(path), hasImageExtension(name), hasXtcExtension(name),
                      hasReflowableBookExtension(name), checkFileExtension(path, ""), checkFileExtension(path, "TxT")})
      std::putchar(flag);
    for (size_t n = 0; n <= name.size() + 2; ++n) {
      std::array<char, 256> buf{};
      sanitizePathComponentForFat32(name.c_str(), buf.data(), n);
      writeBytes(buf.data());
    }
    for (size_t i = 1; i < seeds; ++i) {
      std::putchar(naturalLess(name, names[i]));
      if (!name.empty()) std::putchar(directoryEntryLess(name.c_str(), names[i].c_str()));
    }
  }
  return std::ferror(stdout) ? 1 : 0;
}
