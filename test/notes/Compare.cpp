#include <HalMemory.h>
#include <HalStorage.h>

#include <limits>
#include <random>

#include "VocabularyStore.h"
class Original {
 public:
  static constexpr auto FILE_PATH = VocabularyStore::FILE_PATH;
  static bool append(const VocabularyContext&, std::string_view, std::string_view, std::string_view, bool);
};
#define VocabularyStore Original
#include "legacy/VocabularyStore.cpp"
#undef VocabularyStore
int main() {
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
  fake::syncHeap = 8200;
  check("", "word", "<p>out of memory</p>", true);
  fake::syncHeap = 68000;
  std::mt19937 rng(17);
  for (int i = 0; i < 1200; ++i) {
    std::string bytes(rng() % 5000, ' ');
    for (char& c : bytes) c = char(rng());
    check(bytes.substr(0, 300), bytes.substr(0, 200), bytes, i % 3 == 0);
  }
  printf("%u vocabulary comparisons passed\n", runs);
}
