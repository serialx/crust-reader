#pragma once

#include <string>
#include <string_view>

// Find the closing '>' of a tag without mistaking quoted attribute text for markup.
// Returns npos for an incomplete tag or non-tag '<'; limit is exclusive.
extern "C" bool xp_dictionary_tag_start(const char*, size_t);
extern "C" size_t xp_dictionary_tag_end(const char*, size_t);
extern "C" size_t xp_dictionary_plain(char*, size_t, char);
inline bool htmlTagStart(std::string_view input, size_t pos) {
  return pos < input.size() && xp_dictionary_tag_start(input.data() + pos, input.size() - pos);
}
inline size_t htmlTagEnd(std::string_view input, size_t pos, size_t limit) {
  if (limit > input.size()) limit = input.size();
  if (pos >= limit) return std::string::npos;
  const auto end = xp_dictionary_tag_end(input.data() + pos, limit - pos);
  return end == std::string::npos ? end : pos + end;
}

// Convert an HTML fragment to plain text for the dictionary's plain-text
// fallback. Styling is ignored: block elements become line breaks and HTML
// entities are decoded. A heading becomes a label line of its own: the
// headingMarker byte is written at the start of that line, and the definition
// view draws a line starting with it in bold.
// Reuses the input buffer; move an owned string to avoid copying it.
inline size_t htmlToPlainTextInPlace(char* bytes, size_t size, char marker) {
  return xp_dictionary_plain(bytes, size, marker);
}

inline std::string htmlToPlainText(std::string html, char marker) {
  html.resize(htmlToPlainTextInPlace(html.data(), html.size(), marker));
  return html;
}
