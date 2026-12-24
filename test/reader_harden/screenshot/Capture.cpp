#include <ScreenshotUtil.h>
#include <xp_ffi.h>

#include <cstdio>
#include <cstdlib>
#include <new>

extern "C" void xp_test_screenshot(const XpAppRuntime*, const XpAppResources*, XpAppScreenshot*);

namespace {
GfxRenderer renderer;
size_t refusedBytes;  // The no-throw array of this size gets no memory.
int refusals;
}  // namespace

void* operator new[](size_t size, const std::nothrow_t&) noexcept {
  if (!size || size != refusedBytes) return malloc(size);
  ++refusals;
  return nullptr;
}
void* operator new[](size_t size) {
  if (auto* p = malloc(size)) return p;
  abort();
}
void operator delete[](void* p) noexcept { free(p); }
void operator delete[](void* p, size_t) noexcept { free(p); }

namespace {

// Unused ABI fields must be valid function pointers in Rust.
template <typename T>
T unexpected() {
  T value;
  auto trap = +[] { std::abort(); };
  static_assert(sizeof(value) % sizeof(trap) == 0);
  for (size_t i = 0; i < sizeof(value); i += sizeof(trap))
    memcpy(reinterpret_cast<char*>(&value) + i, &trap, sizeof(trap));
  return value;
}

// With tight, the first choice of file rows gets no memory and the file is made from 64 rows at a time.
void run(Fault failure, const std::vector<std::string>& expected, bool tight = false) {
  bytes.clear();
  writes.clear();
  path.clear();
  events.clear();
  fault = failure;
  paints = refusals = 0;
  const auto original = plane;
  auto runtime = unexpected<XpAppRuntime>();
  runtime.display_geometry = [] { return XpAppDisplayGeometry{.uc8253 = static_cast<uint8_t>(bands)}; };
  runtime.screenshot_source = [](const XpAppScreenshot* info, bool resident, void* context,
                                 XpScreenshotCapture capture) {
    assert(resident == bands);
    ScreenshotUtil::withSource(renderer, *info, resident, context, capture);
  };
  runtime.delay_ms = delay;
  auto resources = unexpected<XpAppResources>();
  resources.screenshot_file = ScreenshotUtil::withFile;
  resources.screenshot_write = ScreenshotUtil::write;
  resources.screenshot_chunk = ScreenshotUtil::chunk;
  resources.screenshot_feedback = ScreenshotUtil::withFeedback;
  resources.screenshot_restore = ScreenshotUtil::restore;
  resources.refresh = [](uint8_t kind) {
    assert(kind == XP_UI_FAST || kind == XP_UI_HALF);
    events.emplace_back(kind == XP_UI_FAST ? "FAST" : "HALF");
    if (!bands) assert((kind == XP_UI_HALF) == renderer.stored.empty());
  };
  XpAppScreenshot info{1, "A/B C", 3, 12, 100, 35, 36};
  xp_test_screenshot(&runtime, &resources, &info);
  assert(!openFile && renderer.stored.empty() && plane == original);
  assert(events == expected);
  if (failure == Fault::Missing) {
    assert(path.empty() && writes.empty());
    return;
  }
  assert(path == "/screenshots/A-B-C/A-B-C_ch4_p12_35pct_123.bmp");
  if (failure == Fault::Open || failure == Fault::Paint || failure == Fault::Header || failure == Fault::Body ||
      (bands && failure == Fault::Close)) {
    assert(bytes.empty());
    if (failure != Fault::Close) assert(writes.size() == (failure == Fault::Open ? 0 : failure == Fault::Body ? 2 : 1));
    return;
  }
  std::vector<uint8_t> bmp;
  assert(xp_assets_screenshot(plane.data(), plane.size(), 792, 528, renderer.orientation, &bmp,
                              [](void* context, const uint8_t* data, size_t size) {
                                auto& out = *static_cast<std::vector<uint8_t>*>(context);
                                out.insert(out.end(), data, data + size);
                                return true;
                              }) == 0);
  assert(bytes == bmp);
  std::vector<size_t> sizes{62};
  const int chunk = !bands ? 1 : tight ? 64 : renderer.orientation % 2 ? 80 : 198;
  for (int y = 0; y < renderer.getScreenHeight(); y += chunk)
    sizes.push_back(std::min(chunk, renderer.getScreenHeight() - y) * ((renderer.getScreenWidth() + 31) / 32 * 4));
  assert(sizes == writes);
  assert(refusals == tight);
  // A landscape file reads each of the seven bands once, also when a chunk lies across two.
  if (bands && renderer.orientation % 2) assert(paints == 7);
}
}  // namespace

int main() {
  for (size_t i = 0; i < plane.size(); ++i) plane[i] = (i * 73 + (i >> 5) * 19) ^ 0xa5;
  for (int orientation = 0; orientation < 4; ++orientation) {
    renderer.orientation = static_cast<GfxRenderer::Orientation>(orientation);
    bands = false;
    run(Fault::Missing, {});
    run(Fault::Open, {"mkdir", "open"});
    for (auto failure : {Fault::Body, Fault::Header}) run(failure, {"mkdir", "open", "close", "remove"});
    run(Fault::Store, {"mkdir", "open", "close", "store"});
    for (auto failure : {Fault::None, Fault::Close})
      run(failure, {"mkdir", "open", "close", "store", "border", "FAST", "delay", "restore", "HALF"});
    bands = true;
    run(Fault::Missing, {});
    run(Fault::Open, {"borrow", "mkdir", "open", "release"});
    for (auto failure : {Fault::Header, Fault::Body, Fault::Paint, Fault::Close})
      run(failure, {"borrow", "mkdir", "open", "close", "remove", "release"});
    // The rows stay lent for the border. replay_ownership/p34 runs it.
    run(Fault::None, {"borrow", "mkdir", "open", "close", "release"});
    refusedBytes = (orientation % 2 ? 80 : 198) * ((renderer.getScreenWidth() + 31) / 32 * 4);
    run(Fault::None, {"borrow", "mkdir", "open", "close", "release"}, true);
    refusedBytes = 0;
  }
}
