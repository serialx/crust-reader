// Included inside presentation_fixture. The test supplies platform leaves and
// prebuilt scenes to the production render, fallback, and comparison methods.
#include <Branding.h>

enum class Fault {
  None,
  Presentation,
  Header,
  Preview,
  Text,
  Scratch,
  Fonts,
  Buffered,
  FallbackRejected,
  Band,
  FirstMismatch,
  LastMismatch
};
static Fault fault;
static unsigned liveChecked;
static bool heldFontCapture;
static unsigned injected, comparisons, equalBands, fallback, completed, errors;
static GfxRenderer* fixtureRenderer;
static HalDisplay* fixtureDisplay;
static constexpr char fixtureVersion[] = "1.2.3";
static MappedInputManager mappedInputManager;
static const char *STR_SETTINGS_TITLE = "Settings", *STR_FILE_TRANSFER = "File Transfer", *STR_BACK = "« Back",
                  *STR_SELECT = "Select", *STR_DIR_UP = "Up", *STR_DIR_DOWN = "Down", *STR_DIR_LEFT = "Left",
                  *STR_DIR_RIGHT = "Right", *STR_CRASH_TITLE = "Crash report", *STR_CRASH_REASON = "Reason";
static const char* tr(const char* value) { return value; }
static bool inject(Fault site) {
  if (fault == Fault::FallbackRejected) {
    if ((injected == 0 && (site == Fault::Presentation || site == Fault::Header)) ||
        (injected == 1 && site == Fault::Buffered)) {
      ++injected;
      return true;
    }
    return false;
  }
  if (fault != site || injected) return false;
  ++injected;
  return true;
}
template <typename T>
struct RecordedDelete {
  void operator()(std::remove_extent_t<T>* p) const {
    assert(liveChecked > 0);
    --liveChecked;
    std::default_delete<T>{}(p);
  }
};
template <typename T>
using Tracked = std::unique_ptr<T, RecordedDelete<T>>;

namespace {
struct RustScreenPresentation;
}
template <typename T, typename... Args>
Tracked<T> allocate(Args&&... args) {
  constexpr auto site = std::is_same_v<T, PreparedHeader>          ? Fault::Header
                        : std::is_same_v<T, PreparedStatusPreview> ? Fault::Preview
                        : std::is_array_v<T>                       ? Fault::Scratch
                                                                   : Fault::Presentation;
  static_assert(site != Fault::Presentation || std::is_same_v<T, RustScreenPresentation>);
  if (inject(site)) return nullptr;
  auto value = ::makeUniqueNoThrow<T>(std::forward<Args>(args)...);
  if (value) ++liveChecked;
  return Tracked<T>(value.release());
}
static void checkRestored() {
  XpPageTarget page{};
  fixtureRenderer->pageTarget(page);
  assert(!page.glyphs.strip && page.glyphs.buffer == fixtureDisplay->getFrameBuffer());
  const auto* fonts = fixtureRenderer->getFontMap().raw();
  assert(liveChecked == 0);
  screenHeap::requireReleased();
  if (heldFontCapture) {
    assert(!xp_font_screen_begin(fonts));
    assert(xp_font_screen_end(fonts));
    heldFontCapture = false;
  }
  assert(xp_font_screen_begin(fonts) && xp_font_screen_end(fonts));
}
static int compareBand(uint8_t* actual, const uint8_t* reference, size_t bytes) {
  const auto stride = fixtureDisplay->getDisplayWidthBytes();
  const auto row = comparisons * GfxRenderer::comparisonBandRows;
  const auto rows = std::min<unsigned>(GfxRenderer::comparisonBandRows, fixtureDisplay->getDisplayHeight() - row);
  assert(reference == fixtureDisplay->getFrameBuffer() + row * stride && bytes == rows * stride);
  if ((row == 0 && inject(Fault::FirstMismatch)) ||
      (row + rows == fixtureDisplay->getDisplayHeight() && inject(Fault::LastMismatch)))
    actual[bytes - 1] ^= 1;
  ++comparisons;
  int result = std::memcmp(actual, reference, bytes);
  if (result == 0) ++equalBands;
  return result;
}
struct RenderLock {};
struct RustActivityAdapter {
  GfxRenderer& renderer;
  const XpUiScene& input;
  XpUiPaint bindings;
  const char* title;
  MappedInputManager::Labels labels;
  std::string name{"owner fixture"};
  unsigned published = 0, rejected = 0;
  bool buildRustScene(XpUiScene& scene) {
    scene = input;
    return true;
  }
  XpUiPaint rustResources() { return bindings; }
  struct ModelLock {
    explicit ModelLock(RustActivityAdapter&) {}
  };
  struct Publication {
    XpUiScene scene{};
    bool ready = false;
  } publication;
  XpUiSceneGate gate{};
  Publication* rustPublication() { return &publication; }
  bool rustSceneCurrent() { return true; }
  void requestUpdate() { std::exit(1); }
  void rustSceneFailed() { ++rejected; }
  void rustPublished() {
    checkRestored();
    ++published;
  }
  void rejectRustScene();
  void publishRustScene(const XpUiScene&);
  bool paintRustScene(const XpUiScene&, bool publish = true);
  void finishPaintedScene(const XpUiScene&, bool);
  void render(RenderLock&&);
};
struct SettingsUiActivity : RustActivityAdapter {
  int kind;
  const XpUiSettingsResources* rows;
  XpUiSettingsRow row{};
  const XpUiSettingsRow* rowAt(int index) {
    assert(rows->row(rows->context, index, &row));
    return &row;
  }
  const char* headerTitle() { return title; }
  const char* headerTrailing() { return nullptr; }
  MappedInputManager::Labels footerLabels() const { return labels; }
  void render(RenderLock&&);
};
struct BootUiActivity : RustActivityAdapter {
  struct ViewData {
    const char *subtitle, *error;
    const std::vector<std::string>*description, *panic;
  };
  bool deferPublication = false, viewsValid = true;
  const ViewData* activeView = nullptr;
  MappedInputManager mappedInput;
  const char* resourceText(uint32_t) const;
  bool paintBootViewInto(XpUiBootView, XpUiRefresh, const ViewData&, uint16_t, const XpUiBuffer&, bool = false);
};
static void logComparison(const char* tag, const char* format, ...) {
  if (strcmp(tag, "FBF") || strncmp(format, "Compared bands=", 15)) return;
  char text[128], expected[128];
  va_list args;
  va_start(args, format);
  vsnprintf(text, sizeof(text), format, args);
  va_end(args);
  const unsigned height = fixtureDisplay->getDisplayHeight(), rows = GfxRenderer::comparisonBandRows;
  snprintf(expected, sizeof(expected), "Compared bands=%u rows=%u last=%u", (height + rows - 1) / rows, height,
           (height - 1) % rows + 1);
  assert(!strcmp(text, expected));
  ++completed;
}
#undef LOG_INF
#undef LOG_ERR
#define LOG_INF(...) logComparison(__VA_ARGS__)
#define LOG_ERR(tag, ...)              \
  do {                                 \
    if (!strcmp(tag, "FBF")) ++errors; \
  } while (false)
#define FREEINK_DEVICE_X3 1
#define makeUniqueNoThrow allocate
#define CROSSPOINT_VERSION fixtureVersion
#define memcmp compareBand
#define display (*fixtureDisplay)
#include "presentation_methods.inc"
#include "simple_owners.inc"
#undef display
#undef memcmp
#undef CROSSPOINT_VERSION
#undef makeUniqueNoThrow
#undef FREEINK_DEVICE_X3

extern "C" uint8_t xp_app_test_simple_screen(const XpAppResources*, uint8_t, const char*, const XpUiScene*,
                                             const XpUiPaint*);
extern "C" uint8_t xp_native_render_target(XpPageTarget* out, XpUiPaint* paint) {
  fixtureRenderer->pageTarget(*out, false);
  if (paint) *paint = fixtureRenderer->uiPaint();
  if (inject(out->glyphs.strip ? Fault::Band : Fault::Buffered)) out->glyphs.bufferLen = 0;
  return fixtureRenderer->getFontCacheManager() != nullptr;
}
static void require(bool ok, const char* reason) {
  if (!ok) {
    fprintf(stderr, "owner differential failed: %s (fault %u comparisons %u matches %u)\n", reason,
            static_cast<unsigned>(fault), comparisons, equalBands);
    std::exit(1);
  }
}

static bool paintFallback(const XpUiScene* scene, const XpUiPaint* resources) {
  checkRestored();
  if (fault == Fault::FallbackRejected && inject(Fault::Buffered)) {
    XpPageTarget page{};
    fixtureRenderer->pageTarget(page);
    page.glyphs.bufferLen = 0;
    return fixtureRenderer->drawUiScene(*scene, page.glyphs, resources);
  }
  return fixtureRenderer->drawUiScene(*scene, resources);
}
static void runOwner(GfxRenderer& renderer, HalDisplay& panel, XpUiScene scene, const XpUiPaint& legacy,
                     uint32_t header, uint32_t footer, const char* title, MappedInputManager::Labels labels, bool crash,
                     int kind, const XpUiSettingsResources* rows, const decltype(panel.pixels)& expected) {
  fixtureRenderer = &renderer;
  fixtureDisplay = &panel;
  scene.refresh = XP_UI_FAST;
  panel.expectedAtRefresh = expected.data();
  const bool native = crash || kind > XP_UI_SETTINGS_ROOT;
  const auto screen = header == 1                      ? XP_SIMPLE_KEYBOARD
                      : kind == XP_UI_SETTINGS_ROOT    ? XP_SIMPLE_SETTINGS_ROOT
                      : header == XP_UI_NETWORK_HEADER ? XP_SIMPLE_NETWORK_MODES
                                                       : XP_SIMPLE_DIALOG;
  const bool hasHeader = std::any_of(scene.commands, scene.commands + scene.command_count,
                                     [&](const XpUiCommand& c) { return c.resource == header; });
  const unsigned count = (panel.getDisplayHeight() + 16) / 17;
  struct Bindings {
    const XpUiPaint& legacy;
    bool native;
  } bindings{legacy, native};
  XpUiPaint resources{
      &bindings, nullptr, nullptr,
      [](void* p, uint32_t id, uint32_t gen) -> uint8_t {
        const auto& b = *static_cast<Bindings*>(p);
        if (b.native && (fault == Fault::Buffered || fault == Fault::Band || fault == Fault::FallbackRejected)) {
          XpPageTarget page{};
          fixtureRenderer->pageTarget(page);
          if (inject(page.glyphs.strip ? Fault::Band : Fault::Buffered)) return 0;
        }
        return b.legacy.resource_valid(b.legacy.context, id, gen);
      },
      [](void* p, const XpGlyphTarget* t, const XpUiCommand* c, XpUiRect clip) {
        const auto& source = static_cast<Bindings*>(p)->legacy;
        source.resource(source.context, t, c, clip);
      }};
  auto services = appTestResources();
  services.paint_scene = [](const XpUiScene* s, const XpUiPaint* p) -> uint8_t {
    ++fallback;
    return paintFallback(s, p);
  };
  RustActivityAdapter base{renderer, scene, resources, title, labels};
  SettingsUiActivity settings{base, kind, rows};
  BootUiActivity boot{base};
  auto update = [&](Fault attempt) {
    fault = attempt;
    injected = comparisons = equalBands = fallback = completed = errors = 0;
    halClock.reset();
    panel.pixels.fill(0x5a);
    const auto before = panel.refreshes;
    if (attempt == Fault::Fonts) {
      assert(xp_font_screen_begin(renderer.getFontMap().raw()));
      heldFontCapture = true;
      ++injected;
    }
    const bool accepted = fault != Fault::Buffered && fault != Fault::FallbackRejected;
    if (!native) {
      const bool result = xp_app_test_simple_screen(&services, screen, title, &scene, &resources);
      require(result == accepted, "Rust buffered result");
      checkRestored();
    } else {
      auto& owner = crash ? static_cast<RustActivityAdapter&>(boot) : static_cast<RustActivityAdapter&>(settings);
      const auto prior = owner.published;
      if (crash) {
        const std::vector<std::string> description{"The device restarted.", "Press Back to continue."};
        const std::vector<std::string> panic{"Panic reason", "Register dump"};
        const BootUiActivity::ViewData view{nullptr, nullptr, &description, &panic};
        XpUiCommand commands[19]{};
        XpUiBuffer arena{commands, nullptr, 19, 0};
        require(boot.paintBootViewInto(XP_UI_BOOT_CRASH, XP_UI_FAST, view, 0, arena) == accepted, "crash result");
        require(boot.activeView == nullptr, "crash owner cleanup");
      } else {
        settings.render({});
      }
      require(owner.publication.ready == accepted && bool(owner.gate.failed) == !accepted, "owner publication gate");
      require(owner.published - prior == unsigned(accepted) && panel.refreshes - before == unsigned(accepted),
              "publication/refresh");
    }
    const bool declined = attempt == Fault::Presentation || attempt == Fault::Header || attempt == Fault::Preview ||
                          attempt == Fault::FallbackRejected;
    require(fallback == unsigned(!native && declined), "Rust fallback count");
    if (attempt == Fault::Text) injected += screenHeap::injected();
    require(injected == unsigned(attempt != Fault::None) + unsigned(attempt == Fault::FallbackRejected),
            "injection reached");
    require(comparisons == ((attempt == Fault::None || attempt == Fault::LastMismatch)
                                ? count
                                : unsigned(attempt == Fault::FirstMismatch)),
            "comparison count");
    require(equalBands == comparisons - unsigned(attempt == Fault::LastMismatch || attempt == Fault::FirstMismatch),
            "matched band count");
    require(completed == unsigned(attempt == Fault::None), "completed comparison log");
    require(errors == unsigned(attempt == Fault::Text || attempt == Fault::Scratch || attempt == Fault::Fonts || attempt == Fault::Band ||
                               attempt == Fault::FirstMismatch || attempt == Fault::LastMismatch),
            "comparison rejection log");
    if (accepted) require(panel.pixels == expected, "legacy frame bytes");
    checkRestored();
  };
  update(Fault::None);
  // Inject once per family. Repeat its normal update after every isolated failure.
  if (renderer.getOrientation() == GfxRenderer::Portrait && !panel.inverted) {
    const size_t requests = screenHeap::preparationRequests();
    require(requests > 0, "text prepared");
    std::printf("Prepared screen=%u settings=%d crash=%d title=%s requests=%zu bytes=%zu\n",
                screen, kind, crash, title ? title : "", requests, screenHeap::heldBytes());
    for (size_t i = 0; i < requests; ++i) {
      screenHeap::failAfter(i);
      update(Fault::Text);
    }
    screenHeap::failAfter(SIZE_MAX);
    for (auto attempt :
         {Fault::Presentation, Fault::Header, Fault::Preview, Fault::Scratch, Fault::Fonts, Fault::Buffered,
          Fault::FallbackRejected, Fault::Band, Fault::FirstMismatch, Fault::LastMismatch}) {
      if (attempt == Fault::Presentation && native) continue;
      if (attempt == Fault::FallbackRejected && native && !hasHeader) continue;
      if (attempt == Fault::Header && !hasHeader) continue;
      if (attempt == Fault::Preview && kind != XP_UI_SETTINGS_STATUS_BAR) continue;
      update(attempt);
      update(Fault::None);
    }
  }
  panel.expectedAtRefresh = nullptr;
}
