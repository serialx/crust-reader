#include <cassert>
#include <cstring>
#include <string>

#include "xp_ui_catalog.h"

struct Rows {
  std::string title = std::string(189, 't');
  std::string subtitle = std::string(100, 's');
  std::string tail = std::string(30, 'x');
  std::string large = std::string(500, 'b');
  std::string longLine = std::string(500, 'c');
  std::string clipped;
  char extra[501]{};
  bool fail = true;
  unsigned allocations = 0, releases = 0;
};

static void detached() {
  Rows rows;
  XpUiCommand commands[7]{};
  for (unsigned i = 0; i < 6; ++i) {
    commands[i].kind = XP_UI_TEXT_HANDLE;
    commands[i].resource = i + 1;
  }
  commands[4].max_lines = 1;
  commands[5].kind = XP_UI_PAGE;
  commands[5].resource = 0x80000017;
  const char* labels[6]{};
  XpUiCatalogLabels saved{};
  char layout[sizeof(XpUiCatalogLayout)]{};
  XpUiCatalogDetach detach{commands, labels, 6};
  auto run = [&]() {
    XpUiCatalogCapture capture{};
    capture.saved = &saved;
    capture.layout_bytes = layout;
    capture.detach = &detach;
    capture.capacity = 7;
    capture.in_flash = [](const char*) -> uint8_t { return 0; };
    capture.value = rows.title.c_str();
    for (;;) {
      auto result = xp_ui_catalog_view(XP_CATALOG_CAPTURE, {.capture = &capture});
      assert(!capture.value);
      rows.clipped.clear();
      if (result == XP_CATALOG_LABEL) {
        switch (capture.handle) {
          case 1:
          case 3:
          case 0x80000014:
            capture.value = rows.subtitle.c_str();
            break;
          case 2:
            capture.value = rows.tail.c_str();
            break;
          case 5:
            capture.value = rows.longLine.c_str();
            break;
          default:
            capture.value = rows.large.c_str();
            break;
        }
      } else if (result == XP_CATALOG_CLIP) {
        assert(capture.clip == commands + 4);
        ++rows.releases;
        rows.clipped = "short";
        capture.value = rows.clipped.c_str();
      } else if (result == XP_CATALOG_SPILL) {
        assert(capture.extra_size == sizeof(rows.extra));
        ++rows.allocations;
        if (rows.fail) return XP_CATALOG_INVALID;
        capture.extra = rows.extra;
        capture.value = rows.title.c_str();
      } else
        return result;
    }
  };
  assert(run() == XP_CATALOG_INVALID);
  assert(commands[0].resource == 1 && rows.allocations == 1);
  rows.fail = false;
  assert(run() == XP_CATALOG_READY);
  assert(rows.allocations == 2 && rows.releases == 3);
  assert(saved.title == saved.strings && saved.qr == labels[0]);
  assert(labels[0] == layout && labels[1] == reinterpret_cast<const char*>(&commands[6]));
  assert(labels[2] == labels[0] && labels[3] == rows.extra && !labels[5]);
  rows.title.clear();
  rows.subtitle.clear();
  rows.tail.clear();
  rows.large.clear();
  assert(strlen(saved.title) == 189 && strlen(saved.qr) == 100 && strlen(labels[1]) == 30);
  assert(strlen(labels[3]) == 500 && strcmp(labels[4], "short") == 0);
  assert(commands[0].resource == 1);
  assert(xp_ui_catalog_view(XP_CATALOG_COMMIT_LABELS, {.detach = &detach}) == XP_CATALOG_READY);
  // The target stores 32-bit addresses. Never dereference truncated host pointers.
  assert(commands[0].resource == uint32_t(uintptr_t(layout)) && commands[5].resource == 0x80000017);
  XpUiScene scene{};
  XpUiCatalogReplay replay{&scene, &saved, commands, 6, 0};
  assert(xp_ui_catalog_view(XP_CATALOG_REPLAY, {.replay = &replay}) == XP_CATALOG_READY);
  assert(scene.commands == commands && scene.command_count == 6 && scene.generation == 1);
  replay.rows = 1;
  assert(xp_ui_catalog_view(XP_CATALOG_REPLAY, {.replay = &replay}) == XP_CATALOG_ROWS);
  saved.popup = 1;
  replay.recorded = 12;
  scene = {};
  assert(xp_ui_catalog_view(XP_CATALOG_REPLAY, {.replay = &replay}) == XP_CATALOG_POPUP);
  scene.commands = commands;
  scene.command_count = 6;
  assert(xp_ui_catalog_view(XP_CATALOG_REPLAY, {.replay = &replay}) == XP_CATALOG_INVALID);
}

static void progress() {
  XpUiCatalogState state{};
  const unsigned sizes[] = {32, 32, 48, 48, 16};
  for (unsigned i = 0; i < 5; ++i) assert(xp_ui_catalog_init(&state, i, -1, 0) == sizes[i]);
  XpUiCommand command{};
  XpUiScene scene{};
  scene.commands = &command;
  scene.command_count = 1;
  XpUiCatalogPaint plan{&state, &scene, 19, 0, 600, 800, 72, 36, {}, 0, 0};
  auto paint = [&]() { return xp_ui_catalog_view(XP_CATALOG_PAINT, {.paint = &plan}); };
  state.mode = XP_UI_CATALOG_DOWNLOADING;
  assert(paint() == XP_CATALOG_BUFFER && !plan.region.h && plan.visit == 19);
  plan.previous = plan.visit;
  assert(paint() == XP_CATALOG_BUFFER && plan.region.y == 72 && plan.region.w == 600 && plan.region.h == 692);
  ++plan.visit;
  assert(paint() == XP_CATALOG_BUFFER && !plan.region.h);
  plan.bands = 1;
  assert(paint() == XP_CATALOG_BANDS && !plan.region.h);
  plan.window = 1;
  assert(paint() == XP_CATALOG_BANDS && plan.region.h == 692);
  state.mode = XP_UI_CATALOG_BROWSING;
  state.kind = XP_UI_CATALOG_EDITOR;
  state.save_error = 1;
  assert(paint() == XP_CATALOG_INVALID && !plan.visit && !plan.region.h);
  command.resource = 0x80000002;
  assert(paint() == XP_CATALOG_SAVE_ERROR);
  state.popup = 1;
  assert(paint() == XP_CATALOG_INVALID);
}

int main() {
  detached();
  progress();
}
