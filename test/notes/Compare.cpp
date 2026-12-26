#include <HalMemory.h>
#include <HalStorage.h>

#include <fstream>
#include <random>
#include <sstream>

#include "VocabularyStore.h"
class Original {
 public:
  static constexpr auto FILE_PATH = VocabularyStore::FILE_PATH;
  static bool append(const VocabularyContext&, std::string_view, std::string_view, std::string_view, bool);
};
#define VocabularyStore Original
#include "legacy/VocabularyStore.cpp"
#undef VocabularyStore
extern "C" void xp_test_fail_allocation_after(size_t);

int main(int argc, char** argv) {
  using namespace fixture;
  unsigned runs = 0;
  auto check = [&](std::string initial, std::string word, std::string text, bool html = false, bool faults = false) {
    VocabularyContext ctx{word,      text,  "S", runs % 2 ? std::optional<float>(1.23456789f) : std::nullopt,
                          "Chapter", 65535, 42,  runs % 2 ? UINT32_MAX : 123};
    int last = 0;
    for (int i = 0; i <= last; ++i) {
      card = {initial, {}, i};
      bool ok = Original::append(ctx, word, word, text, html);
      auto expected = card;
      if (faults && i == 0) last = card.events.size();
      card = {initial, {}, i};
      bool result = VocabularyStore::append(ctx, word, word, text, html);
      assert(result == ok && expected == card);
      card.bytes += '!';
      assert(!(expected == card));
      card = expected;
      card.events.push_back("extra write");
      assert(!(expected == card));
      ++runs;
    }
  };
  for (std::string tail :
       {"", "{}\n", "{}", "{}\r", "bad", "{[}]", "{\"a\":\"}\\\"\"}", "{[[[[[[[[]]]]]]]]}", "{} {}", "{\"a\":"}) {
    check("old\n" + tail, "word", std::string(2050, 'x'), false, true);
  }
  check(std::string(500, 'x'), "x", "y", false, true);
  check("", "", "a");
  check("", "a", "");
  for (auto text : {"<b></b>", "<h1 a='>'>test</h1><p>&amp;</p>", "<!-- > --> <p> Hi", "<a", " <", "&#32;", "\v "})
    check("", "html", text, true, true);
  for (int n : {15, 16, 159, 160, 161, 2047, 2048, 2049, 4095, 4096, 4097, 16383, 16384, 16385}) {
    check("", "html", std::string(n, ' ') + "<b>word</b>", true);
    check("", "html", std::string(n, 'a') + "&amp;tail", true);
    check("", "word", std::string(n, 'a') + "\n" + std::string(2100, 'b'));
  }
  for (int i = 1; i < argc; ++i) check("", "Oracle", argv[i], true);
  const std::string markup = "<h2 title='>'>語</h2><!-->--><p>é&amp;&#x1F600;<br/>last line</p>";
  for (size_t i = 0; i <= markup.size(); ++i) {
    check("", "cut", markup.substr(0, i), true);
    check("", "window", std::string(4096 - i, 'x') + markup, true);
  }
  for (int edge : {15, 16, 128, 160, 512, 2048, 4096, 16384}) {
    for (std::string rune : {"é", "語", "😀"}) {
      for (size_t i = 0; i <= rune.size(); ++i) {
        check("", "utf8", std::string(edge - i, 'x') + rune + "last", true);
        check("", "scan", std::string(edge - i, ' ') + rune + "last", true);
      }
    }
  }
  fake::syncHeap = 8200;
  check("", "word", "<p>out of memory</p>", true);
  fake::syncHeap = 68000;
  card = {};
  xp_test_fail_allocation_after(0);
  assert(!VocabularyStore::append({}, "word", "word", "<p>long enough for a heap block</p>", true));
  assert(card.events.empty());
  assert(VocabularyStore::append({}, "word", "word", "<p>tiny</p>", true));
  xp_test_fail_allocation_after(SIZE_MAX);
  std::ifstream golden("test/dictionary_engine/golden.txt");
  unsigned fixtures = 0;
  for (std::string line; std::getline(golden, line);) {
    if (!line.starts_with("definition ")) continue;
    std::istringstream row(line);
    size_t size;
    std::string key, encoded;
    assert(row >> key >> size >> encoded);
    if (encoded.size() != 16 + 2 * size) continue;
    std::string definition;
    for (size_t i = 16; i < encoded.size(); i += 2)
      definition.push_back(static_cast<char>(std::stoi(encoded.substr(i, 2), nullptr, 16)));
    check("", "public", definition);
    check("", "public", definition, true);
    ++fixtures;
  }
  assert(fixtures);
  std::mt19937 rng(17);
  for (int i = 0; i < 1200; ++i) {
    std::string bytes(rng() % 5000, ' ');
    for (char& c : bytes) c = char(rng());
    check(bytes.substr(0, 300), bytes.substr(0, 200), bytes, i % 3 == 0);
  }
  printf("%u vocabulary comparisons passed\n", runs);
}
