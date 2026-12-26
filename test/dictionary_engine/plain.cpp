#include <cassert>
#include <string>
#include <vector>

#define htmlTagStart legacyStart
#define htmlTagEnd legacyEnd
#define htmlToPlainTextInPlace legacyCompact
#define htmlToPlainText legacyPlain
#include "legacy/HtmlToPlainText.cpp"
#undef htmlTagStart
#undef htmlTagEnd
#undef htmlToPlainTextInPlace
#undef htmlToPlainText
#include "HtmlToPlainText.h"

int main(int argc, char** argv) {
  for (int i = 1; i < argc; ++i) {
    const std::string html = std::string("<h2>Oracle</h2><p>") + argv[i] + "</p>";
    assert(legacyPlain(html, 1) == htmlToPlainText(html, 1));
  }
  const std::vector<std::string> parts{"",
                                       "<h3>",
                                       "</H3>",
                                       "<!-->",
                                       "<!--x-->",
                                       "<p>",
                                       "<a b='>'>",
                                       "<br/>",
                                       "&#0;",
                                       "&#xD800;",
                                       "&nbsp;",
                                       "&amp;",
                                       "&#12345678;",
                                       " < ",
                                       "  \n",
                                       "\r\t",
                                       "word",
                                       "日本語",
                                       std::string("a\0b", 3)};
  size_t detected = 0;
  for (const auto& a : parts)
    for (const auto& b : parts)
      for (const auto& c : parts) {
        const auto text = a + b + c;
        for (char marker : {1, 35}) {
          auto expected = legacyPlain(text, marker);
          assert(expected == htmlToPlainText(text, marker));
          detected += expected != htmlToPlainText(text, marker + 1);
        }
        for (size_t i = 0; i < text.size(); ++i) {
          if (text[i] != '<') continue;
          assert(legacyStart(text, i) == htmlTagStart(text, i));
          for (size_t limit = i; limit <= text.size(); ++limit)
            assert(legacyEnd(text, i, limit) == htmlTagEnd(text, i, limit));
        }
      }
  assert(detected);
}
