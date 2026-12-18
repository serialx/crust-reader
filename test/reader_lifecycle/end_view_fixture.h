#pragma once

#include <xp_epub_session.h>

#include <cassert>

// The lifecycle oracles observe the actual Rust scene at the buffered paint boundary.
struct EndViewFixture {
  XpUiReaderListState state{}, next{};
  XpUiReaderTheme theme{};
  XpUiReaderHitLayout hits{};
  XpUiCommand commands[16]{};
  bool locked = false;

  static void sample(XpUiReaderTheme* out, XpUiReaderThemeFacts* facts, uint8_t toolbar) {
    assert(!toolbar);
    *out = {};
    out->screen = out->safe = {0, 0, 480, 800};
    out->row_min = 48;
    out->scroll_width = 4;
    *facts = {};
  }

  void loan(uint8_t phase, XpEpubEndView& frame, uint16_t count) {
    switch (phase) {
      case XP_EPUB_END_SNAPSHOT:
        assert(!locked && count <= 4);
        xp_ui_reader_list_init(&state, 0);
        frame = {};
        frame.snapshot = state;
        frame.theme = &theme;
        frame.next = &next;
        frame.commands = commands;
        frame.count = count;
        for (unsigned i = 0; i < count; ++i) frame.labels[i] = {reinterpret_cast<const uint8_t*>("Book"), 4};
        break;
      case XP_EPUB_END_LOCK_VIEW:
        assert(!locked);
        locked = true;
        frame.state = &state;
        frame.hits = &hits;
        break;
      case XP_EPUB_END_COMMIT:
        assert(locked && !state.list.follow && hits.generation == 1);
        locked = false;
        break;
      default:
        assert(false);
    }
  }

  static void check(const XpUiScene& scene, const XpUiPaint& paint, unsigned count) {
    assert(scene.command_count && scene.command_count <= 16 && scene.refresh == XP_UI_FAST);
    assert(scene.commands[0].resource == XP_UI_READER_TITLE);
    unsigned labels = 0;
    bool footer = false;
    for (unsigned i = 0; i < scene.command_count; ++i) {
      const auto h = scene.commands[i].resource;
      if (!h) continue;
      assert(paint.resource_valid(paint.context, h, 1));
      assert(!paint.resource_valid(paint.context, h, 2));
      if (h == XP_UI_READER_FOOTER) footer = true;
      if (h <= 4) ++labels;
    }
    assert(labels == count && footer == (count != 0));
  }
};
