#include <Epub/Page.h>

#include "../reader_section/ReaderSectionFixture.h"
using Section = ReaderSectionFixture;
#include <GfxRenderer.h>
#include <unistd.h>

#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <functional>
#include <iterator>
#include <vector>

#include "../section_io/SectionTestCodec.h"

const XpEpubLeaves& sectionFixtureLeaves(GfxRenderer&);
size_t sectionHashAllocationWindow(bool);

namespace {
void require(bool ok, const char* message) {
  if (!ok) {
    fprintf(stderr, "FAILED: %s\n", message);
    std::exit(1);
  }
}
ReaderRenderSpec spec() {
  ReaderRenderSpec value;
  value.fontId = 16;
  value.viewportWidth = 180;
  value.viewportHeight = 220;
  value.embeddedStyle = false;
  return value;
}
std::vector<uint8_t> contents(const char* path) {
  std::ifstream file(path, std::ios::binary);
  return {std::istreambuf_iterator<char>(file), {}};
}
void html(size_t paragraphs) {
  std::filesystem::create_directories("book");
  std::ofstream file("book/chapter.xhtml");
  file << "<html><body>";
  for (size_t i = 0; i < paragraphs; ++i)
    file << "<p id='p" << i << "'>Alpha beta gamma delta epsilon zeta eta theta.</p>";
  file << "<a id='eof'></a></body></html>";
}
void reset() { std::filesystem::remove_all("cache"); }
void snapshot(Section& section, const char* label) {
  const auto estimate = section.estimatedTotalPages();
  require(estimate == section.estimatedTotalPages(), "estimate advances without parser progress");
  require(estimate >= section.pageCount, "estimate below readable pages");
  printf("state %s %u %u %d %d %d\n", label, section.pageCount, estimate, section.isBuilding(),
         section.isBuildComplete(), section.isPartial());
}
void inspect(Section& section) {
  for (int index : {-1, 0, static_cast<int>(section.pageCount) - 1, static_cast<int>(section.pageCount)}) {
    const auto page = section.loadPage(index);
    printf("read %d %d\n", index, bool(page));
  }
  for (const char* key : {"p0", "p10", "eof", "missing"}) {
    const auto page = section.findAnchor(key);
    printf("anchor %s %d %u\n", key, page.has_value(), page.value_or(0));
  }
  printf("toc %d\n", section.getTocIndexForPage(section.pageCount - 1));
}
void lut(const std::shared_ptr<ReaderSectionInput>& epub, GfxRenderer& renderer) {
  for (uint16_t count : {0, 1, 400}) {
    reset();
    std::filesystem::create_directories("cache/sections");
    HalFile file;
    require(file.open("cache/sections/0.bin", "wb"), "fixture open");
    auto header = sectioncodec::header(spec(), count);
    header.values[0] = XP_SEC_VERSION;
    header.values[16] = XP_SEC_HEADER_SIZE + count * 6;
    header.values[17] = header.values[16] + count * 4;
    header.values[18] = header.values[17] + 2;
    header.values[19] = header.values[18] + 2 + count * 2;
    header.values[20] = header.values[19] + count * 2;
    require(sectioncodec::write(file, header), "header");
    const uint8_t emptyPage[6]{};
    for (size_t i = 0; i < count; ++i) require(file.write(emptyPage, 6) == 6, "page");
    for (size_t i = 0; i < count; ++i)
      require(sectioncodec::writeValue(file, XP_SEC_U32, XP_SEC_HEADER_SIZE + i * 6), "page LUT");
    require(sectioncodec::writeValue(file, XP_SEC_U16, 0), "empty anchors");
    require(sectioncodec::writeValue(file, XP_SEC_U16, count), "paragraph count");
    for (size_t i = 0; i < count * 2; ++i)
      require(sectioncodec::writeValue(file, XP_SEC_U16, i % count), "paragraph/list LUT");
    for (size_t i = 0; i < count; ++i)
      require(sectioncodec::writeValue(file, XP_SEC_U32, i * 10000000u), "visible LUT");
    file.close();
    Section section(epub, 0, renderer);
    require(section.loadSectionFile(spec()), "load empty/one/large LUT");
    require(section.pageCount == count, "LUT count");
    require(!section.loadPage(count), "page after LUT");
    for (uint16_t i = 0; i < count; ++i) {
      require(bool(section.loadPage(i)), "LUT page");
      require(section.getParagraphIndexForPage(i) == i, "paragraph field");
      require(section.getVisibleTextOffsetForPage(i) == i * 10000000u, "full-width visible field");
    }
    snapshot(section, "lut");
  }
}
void lifecycle(const std::shared_ptr<ReaderSectionInput>& epub, GfxRenderer& renderer, bool interleaved) {
  html(900);
  std::vector<uint8_t> uninterrupted;
  {
    Section section(epub, 0, renderer);
    require(section.createSectionFile(spec()), "one-shot build");
    require(section.pageCount > 100, "fixture must grow LUT nodes");
    uninterrupted = contents("cache/sections/0.bin");
  }
  reset();
  {
    Section section(epub, 0, renderer);
    require(section.startBuild(spec()), "start");
    require(!section.startBuild(spec()), "duplicate start");
    snapshot(section, "start");
    while (!section.isBuildComplete()) {
      if (interleaved) inspect(section);
      require(section.buildSomeMore(0, [] { return true; }), "yield step");
      snapshot(section, "advance");
      if (interleaved) inspect(section);
    }
    require(contents("cache/sections/0.bin") == uninterrupted, "reads disturbed writer or yield changed bytes");
    const auto eof = section.findAnchor("eof");
    printf("eof %d %u %u\n", eof.has_value(), eof.value_or(0), section.pageCount);
  }
  for (int advance : {1, 50}) {
    reset();
    {
      Section partial(epub, 0, renderer);
      require(partial.startBuild(spec()) && partial.buildSomeMore(25), "partial setup");
      partial.suspendBuild();
      require(partial.isPartial() && !partial.isBuilding(), "suspended state");
      snapshot(partial, "suspended");
    }
    const auto before = contents("cache/sections/0.bin");
    Section resumed(epub, 0, renderer);
    require(resumed.loadSectionFile(spec()), "partial reopen");
    const auto oldCount = resumed.pageCount;
    require(resumed.startBuild(spec()) && resumed.buildSomeMore(advance), "partial rebuild");
    inspect(resumed);
    snapshot(resumed, "rebuilding");
    resumed.suspendBuild();
    snapshot(resumed, "resuspended");
    if (advance == 1) {
      require(resumed.pageCount == oldCount, "less-complete rebuild replaced partial count");
      require(contents("cache/sections/0.bin") == before, "less-complete rebuild replaced partial bytes");
    } else {
      require(resumed.pageCount > oldCount, "more-complete rebuild did not replace partial");
    }
    require(resumed.startBuild(spec()), "restart before abandon");
    resumed.abandonBuild();
    require(!resumed.isBuilding() && !resumed.isPartial() && resumed.pageCount == 0, "abandon state");
  }
}
void fontFailureResume(const std::shared_ptr<ReaderSectionInput>& epub, GfxRenderer& renderer) {
  std::filesystem::create_directories("book");
  {
    std::ofstream file("book/chapter.xhtml");
    file << "<html><body>";
    for (int i = 0; i < 120; ++i) file << "<p>Alpha <big>beta</big> gamma delta epsilon.</p>";
    file << "</body></html>";
  }
  auto settings = spec();
  settings.embeddedStyle = true;
  renderer.sdFont = true;
  renderer.setFontVariantProvider({});
  std::vector<uint8_t> expected;
  {
    Section section(epub, 0, renderer);
    require(section.createSectionFile(settings), "one-shot base font");
    expected = contents("cache/sections/0.bin");
    require(!expected.empty() && renderer.fontPreparations, "missing SD preparation");
  }
  reset();
  // The SD catalog returns zero when the selected size cannot be loaded.
  struct Variant {
    GfxRenderer& renderer;
    size_t failures = 0;
  } variant{renderer};
  renderer.setFontVariantProvider({&variant, [](void* context, int, float) {
                                     auto& v = *static_cast<Variant*>(context);
                                     constexpr int missingSize = 12345;
                                     if (v.renderer.ensureFontLoaded(missingSize)) return missingSize;
                                     ++v.failures;
                                     return 0;
                                   }});
  {
    Section partial(epub, 0, renderer);
    require(partial.startBuild(settings) && partial.buildSomeMore(2), "partial font fallback");
    partial.suspendBuild();
    require(partial.isPartial() && variant.failures, "missing SD variant failure before suspension");
  }
  renderer.preparedAdvances.clear();
  variant.failures = renderer.fontPreparations = 0;
  {
    Section resumed(epub, 0, renderer);
    require(resumed.loadSectionFile(settings) && resumed.startBuild(settings), "resume font fallback");
    while (!resumed.isBuildComplete())
      require(resumed.buildSomeMore(0, [] { return true; }), "yield during font fallback");
    require(variant.failures && renderer.fontPreparations, "missing resumed SD fallback or preparation");
    require(contents("cache/sections/0.bin") == expected, "font fallback changed section bytes after resume");
  }
  renderer.setFontVariantProvider({});
}
size_t writes = 0, shortAt = 0;
size_t shortWrite(const char*, size_t, size_t length) {
  ++writes;
  return writes == shortAt && length ? length - 1 : length;
}
void shortWrites(const std::shared_ptr<ReaderSectionInput>& epub, GfxRenderer& renderer, size_t target) {
  html(12);
  shortAt = target;
  HalFileTest::writeLimit = shortWrite;
  {
    Section section(epub, 0, renderer);
    printf("create %d\n", section.createSectionFile(spec()));
    snapshot(section, "short-write");
  }
  HalFileTest::writeLimit = nullptr;
  printf("writes %zu\n", writes);
  std::vector<std::filesystem::path> paths;
  for (const auto& entry : std::filesystem::recursive_directory_iterator("cache"))
    if (entry.is_regular_file()) paths.push_back(entry.path());
  std::sort(paths.begin(), paths.end());
  for (const auto& path : paths) {
    printf("file %s ", path.c_str());
    for (const auto byte : contents(path.c_str())) printf("%02x", byte);
    puts("");
  }
}

void nativeHash(const std::shared_ptr<ReaderSectionInput>& epub, GfxRenderer& renderer) {
  const auto hash = sectionFixtureLeaves(renderer).native_path_hash;
  const auto wire = [](const std::string& value) {
    return XpAppText{reinterpret_cast<const uint8_t*>(value.data()), value.size()};
  };
  const std::vector<std::string> spans = {"",
                                          "a",
                                          std::string(15, 'a'),
                                          std::string(16, 'a'),
                                          std::string(8192, 'x'),
                                          "한국어/日本語/é",
                                          std::string("a\0b", 3),
                                          "/books/example.epub",
                                          "/books/한국어 장편.epub"};
  for (const auto& span : spans) {
    const auto expected = std::hash<std::string>{}(span);
    sectionHashAllocationWindow(true);
    const auto actual = hash(wire(span));
    const auto allocations = sectionHashAllocationWindow(false);
    require(actual == expected, "native string/view hash parity");
    require(allocations == 0, "native hash allocated");
    require("/.crosspoint/epub_" + std::to_string(actual) == "/.crosspoint/epub_" + std::to_string(expected),
            "native cache directory changed");
    printf("native-hash bytes=%zu hash=%llu allocations=%zu\n", span.size(), static_cast<unsigned long long>(actual),
           allocations);
  }
  sectionHashAllocationWindow(true);
  const auto empty = hash({nullptr, 0});
  const auto emptyAllocations = sectionHashAllocationWindow(false);
  require(emptyAllocations == 0 && empty == std::hash<std::string>{}(std::string()), "null empty hash");

  // Real collisions for libc++ CityHash64 and libstdc++ Murmur64/32, verified by the installed leaf.
  const std::pair<std::string, std::string> pairs[] = {{"anchor_collision", "e605I-LI3EE-8zPW"},
                                                       {"anchor_collision", "Z1RhvLesZL8lOngE"},
                                                       {"anchor_000062648", "anchor_000072512"}};
  std::pair<std::string, std::string> collision;
  for (const auto& pair : pairs)
    if (hash(wire(pair.first)) == hash(wire(pair.second))) collision = pair;
  require(!collision.first.empty() && collision.first != collision.second, "actual native collision pair");
  reset();
  std::filesystem::create_directories("book");
  epub->toc = {{0, ""}, {0, collision.first}};
  const std::string longAnchor(8192, 'z');
  epub->toc.push_back({0, longAnchor});
  {
    std::ofstream file("book/chapter.xhtml");
    file << "<html><body><p id='" << collision.first << "'>First anchor.</p><p id='" << longAnchor
         << "'>Long anchor.</p>";
    for (unsigned i = 0; i < 140; ++i) {
      const auto id = "multibatch_anchor_" + std::to_string(i);
      epub->toc.push_back({0, id});
      file << "<p id='" << id << "'>Alpha beta gamma delta epsilon zeta eta theta.</p>";
    }
    file << "</body></html>";
  }
  epub->toc.push_back({0, collision.second});
  const auto check = [&](Section& section, const char* phase) {
    const auto firstPage = section.findAnchor(collision.first);
    require(firstPage.has_value(), "matching collision anchor missing");
    require(!section.findAnchor(collision.second), "nonmatching collision anchor unexpectedly exists");
    for (const int page : {static_cast<int>(*firstPage), static_cast<int>(section.pageCount) - 1}) {
      int expected = 0, latest = 0;
      for (size_t i = 1; i < epub->toc.size(); ++i) {
        const auto found = section.findAnchor(epub->toc[i].anchor);
        if (found && *found <= page && *found >= latest) {
          latest = *found;
          expected = i;
        }
      }
      const auto selected = section.getTocIndexForPage(page);
      require(selected == expected, "actual hash TOC collision/batch selection");
      printf("native-hash-toc %s page=%d selected=%d targets=%zu\n", phase, page, selected, epub->toc.size());
    }
  };
  {
    Section active(epub, 0, renderer);
    require(active.startBuild(spec()) && active.buildSomeMore(10), "active TOC build");
    require(active.isBuilding() && active.pageCount > 2, "active TOC partial state");
    check(active, "active");
    active.suspendBuild();
    require(active.isPartial(), "disk partial TOC state");
    check(active, "disk-partial");
  }
  {
    Section disk(epub, 0, renderer);
    require(disk.loadSectionFile(spec()), "disk TOC reopen");
    check(disk, "disk-reopen");
    require(disk.createSectionFile(spec()), "complete TOC build");
    check(disk, "disk-complete");
  }
}
size_t rowFaultOffset, rowFaultSkip, rowFaultHits, rowFaultVisits;
void metadataFailure(const std::shared_ptr<ReaderSectionInput>& epub, GfxRenderer& renderer) {
  // Fail both initial spine uses and both passes over a middle TOC row.
  for (size_t row : {size_t(0), size_t(2)})
    for (size_t skip : {size_t(0), size_t(1)}) {
      reset();
      html(100);
      auto section = Section::tryOpen(*epub, 0, renderer);
      require(bool(section), "healthy book loads before metadata fault");
      const auto book = contents("cache/book.bin");
      const auto u32 = [&](size_t at) {
        require(at + 4 <= book.size(), "fixture metadata offset");
        return uint32_t(book[at]) | uint32_t(book[at + 1]) << 8 | uint32_t(book[at + 2]) << 16 |
               uint32_t(book[at + 3]) << 24;
      };
      rowFaultOffset = u32(u32(1) + row * 4);
      rowFaultSkip = skip;
      rowFaultHits = rowFaultVisits = 0;
      std::filesystem::create_directories("cache/html");
      std::filesystem::copy_file("book/chapter.xhtml", "cache/html/0.html",
                                 std::filesystem::copy_options::overwrite_existing);
      HalFileTest::readLimit = [](const char* path, size_t at, size_t count) -> size_t {
        if (std::string(path) == "cache/book.bin" && at == rowFaultOffset && rowFaultVisits++ == rowFaultSkip) {
          ++rowFaultHits;
          return count ? count - 1 : 0;
        }
        return count;
      };
      const bool saved = section->createSectionFile(spec());
      HalFileTest::readLimit = nullptr;
      require(rowFaultHits == 1, "fault reached requested metadata query pass");
      require(!saved, "failed row cannot publish a complete section");
      require(!section->isBuilding() && !section->isBuildComplete(), "failed row leaves no active or complete build");
      require(!std::filesystem::exists("cache/sections/0.bin"), "no section file from failed row");
      require(!std::filesystem::exists("cache/sections/0.bin.part"), "failed-row temporary section removed");
      require(std::filesystem::exists("cache/html/0.html"), "healthy reused HTML retained");
      require(section->createSectionFile(spec()), "section can retry after metadata read recovers");
      require(section->getPageForAnchor("p10").has_value(), "retry retains TOC anchors");
      printf("metadata failure row=%zu pass=%zu rejected and recovered\n", row, skip);
      // The first read collects candidates; later reads verify anchor hashes.
      rowFaultOffset = u32(u32(1) + 3 * 4);
      for (size_t queryPass : {size_t(0), size_t(1)}) {
        rowFaultSkip = queryPass;
        rowFaultHits = rowFaultVisits = 0;
        HalFileTest::readLimit = [](const char* path, size_t at, size_t count) -> size_t {
          if (std::string(path) == "cache/book.bin" && at == rowFaultOffset && rowFaultVisits++ == rowFaultSkip) {
            ++rowFaultHits;
            return count ? count - 1 : 0;
          }
          return count;
        };
        const int selected = section->getTocIndexForPage(section->pageCount - 1);
        HalFileTest::readLimit = nullptr;
        require(rowFaultHits == 1, "TOC selection fault reached");
        require(selected == -1, "failed TOC query cannot return a partial selection");
      }
    }
}
}  // namespace

int main(int argc, char** argv) {
  require(argc >= 2, "mode required");
  char directory[] = "/tmp/section-behavior-XXXXXX";
  require(mkdtemp(directory), "temporary directory");
  const auto original = std::filesystem::current_path();
  std::filesystem::current_path(directory);
  auto epub = std::make_shared<ReaderSectionInput>();
  epub->spine = {{"chapter.xhtml"}};
  epub->toc = {{0, ""}, {0, "p0"}, {0, "p10"}, {0, "eof"}};
  GfxRenderer renderer;
  const std::string mode = argv[1];
  if (mode == "lut")
    lut(epub, renderer);
  else if (mode == "lifecycle" || mode == "interleaving")
    lifecycle(epub, renderer, mode == "interleaving");
  else if (mode == "font-resume")
    fontFailureResume(epub, renderer);
  else if (mode == "short")
    shortWrites(epub, renderer, argc == 3 ? std::strtoull(argv[2], nullptr, 10) : 0);
  else if (mode == "metadata-failure")
    metadataFailure(epub, renderer);
  else if (mode == "native-hash")
    nativeHash(epub, renderer);
  else
    require(false, "unknown mode");
  std::filesystem::current_path(original);
  std::filesystem::remove_all(directory);
}
