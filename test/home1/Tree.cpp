#include <LibraryBuilder.h>
#include <LibraryMetadata.h>

#include <cstdio>
#include <fstream>
#include <string>

using namespace library;

static void dump(const std::string& s) {
  printf("%zu:", s.size());
  fwrite(s.data(), 1, s.size(), stdout);
}

int main(int argc, char** argv) {
  if (argc != 2) return 2;
  for (int i = 0; i < 256; ++i) dump(clixValidityName(static_cast<ClixValidity>(i)));
  std::ifstream input(argv[1], std::ios::binary);
  const std::string fixture{std::istreambuf_iterator<char>(input), {}};
  if (fixture.empty()) return 3;
  for (int count : {0, 1, 300, 12}) {
    fake::reset();
    fake::add("/", "");
    fake::files["/"]->directory = true;
    for (int i = 0; i < count; ++i) {
      std::string path = count == 12 ? "/a/b/c/d/e/" : "/";
      if (count == 12 && i == 3) path += "f/g/";
      if (count == 12 && i == 4) path += "\xff";
      path += "Book " + std::to_string(i) + ".epub";
      fake::add(path, i == 0 ? fixture : "test", 1 + i);
      bookMetadata[path] = {"Title " + std::to_string(i), "Author", i % 4 != 2};
    }
    for (int phase = 0; phase < 6; ++phase) {
      if (phase == 2) fake::files.at(libraryIndexPath())->bytes.resize(15);
      if (phase == 3) fake::files.at(libraryIndexPath())->bytes[0] ^= 1;
      if (phase == 4) {
        fake::add("/new.txt");
        fake::failWrite = 0;
      }
      if (phase == 5) fake::failRename = 1;
      BuildStats stats{};
      bool ok = buildLibraryIndex("/", stats, true);
      printf("%d %u %u %u %u %d\n", ok, stats.books, stats.folders, stats.parsed, stats.metadataReused,
             stats.indexReplaced);
      for (auto& event : fake::trace) dump(event);
      fake::trace.clear();
      for (auto& [name, file] : fake::files) {
        dump(name);
        dump({file->bytes.begin(), file->bytes.end()});
      }
      if (ok != (phase < 4)) return 4;
    }
  }
}
