#include <unistd.h>

#include <fstream>

#include "FontManifestReader.h"
#include "test/ScopedTempDir.h"

// Each test process owns its open file through the last query.
extern "C" XpJsonInput manifest_fixture(bool truncated) noexcept {
  static ScopedTempDir dir;
  static HalFile file;
  const auto path = dir.path() / "manifest.json";
  if (truncated) {
    std::ofstream(path) << R"({"families":[{"name":"A"},)";
  } else {
    std::ofstream(path) << R"({"unknown":{"families":[{}]},"padding":")" << std::string(520, 'x')
                        << R"(","famili\u0065s":[{"name":"A,]"},{"name":"B"}],"version":1})";
  }
  if (!file.open(path.c_str(), "rb")) std::abort();
  static FontManifestReader reader(file);
  return reader.source();
}
