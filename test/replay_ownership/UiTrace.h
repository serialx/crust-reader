// Records each measurement and draw of an SDK component in order.
#pragma once
#include <FreeInkUI.h>

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>

namespace fui = freeink::ui;

struct Trace : fui::DrawTarget {
  mutable std::string log;
  template <class... Args>
  void add(const char* format, Args... args) const {
    char line[512];
    snprintf(line, sizeof(line), format, args...);
    log += line;
  }
  void style(fui::TextStyle s) const {
    add(" %d %d %d %d %d %d %d\n", s.font, int(s.align), int(s.color), s.maxLines, s.bold, s.inverted, int(s.rotation));
  }
  fui::Size measureText(fui::FontId font, const char* s, fui::TextStyle t) const override {
    add("measure %d %s", font, s);
    style(t);
    return {static_cast<int16_t>((t.bold ? 7 : 6) * strlen(s)), 16};
  }
  int16_t lineHeight(fui::FontId) const override { return 16; }
  void paint(const char* op, fui::Rect r, fui::Paint p, int width, int radius, int corners) {
    add("%s %d %d %d %d %d %d %d %d %d\n", op, r.x, r.y, r.width, r.height, int(p.kind), int(p.color), width, radius,
        corners);
  }
  void fill(fui::Rect r, fui::Paint p, uint8_t radius, uint8_t corners) override {
    paint("fill", r, p, 0, radius, corners);
  }
  void stroke(fui::Rect r, fui::Paint p, uint8_t width, uint8_t radius, uint8_t corners) override {
    paint("stroke", r, p, width, radius, corners);
  }
  void text(fui::Rect r, const char* s, fui::TextStyle t) override {
    add("text %d %d %d %d %s", r.x, r.y, r.width, r.height, s);
    style(t);
  }
  void line(fui::Point, fui::Point, uint8_t, fui::Paint) override { abort(); }
  void triangle(fui::Point, fui::Point, fui::Point, fui::Paint) override { abort(); }
  void bitmap(fui::Rect r, fui::BitmapRef b, fui::BitmapMode mode, fui::Paint p, fui::Rotation rotation) override {
    add("bitmap %d %d %d %d %d %d %d %d %d %d", r.x, r.y, r.width, r.height, b.width, b.height, int(b.format),
        int(mode), int(p.color), int(rotation));
    // An SDK bitmap and a firmware copy can have different addresses.
    for (int i = 0; b.data && i < b.height * ((b.width + 7) / 8); ++i) add(" %02x", b.data[i]);
    log += "\n";
  }
  // The ink is lower and shorter than the line box, and depends on the text.
  fui::Rect inkBounds(fui::FontId font, const char* s, fui::TextStyle t) const override {
    add("ink %d %s", font, s);
    style(t);
    return {0, static_cast<int16_t>(3 + strlen(s) % 2), static_cast<int16_t>(6 * strlen(s)), 9};
  }
};
