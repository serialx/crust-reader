"""Compare viewer admission and device recovery guards with the frozen native path."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(root / "test/reader_lifecycle"))
from test_popup_resource import definition
sys.path.insert(0, str(root / "test"))
from theme_oracle import popup_parent, theme

code = r"""
#include <cassert>
#include <cstdint>
#include <initializer_list>
#include <iostream>
#include <optional>
#include <string>
std::string events;
bool owned, hasOrigin, splash, installed, other, overlay, hasSource, initialized;
extern "C" bool failed_retry();
extern "C" void trace(uint8_t c) { events += c; }
void event(char c) { assert(owned); events += c; }

struct Rect { int x, y, width, height; };
struct XpUiRect { int16_t x, y, w, h; };
struct GfxRenderer;
extern GfxRenderer renderer;
struct PopupRequest { const char* message; const Rect& bounds; int progress; void (*refresh)(const GfxRenderer&); };
struct PresentationRows { void* owner; bool (*popup)(void*, const PopupRequest&); };
bool held, admitted, prepared, band;
int transfers, transient, whiteCalls, borrows;
void refreshPopup(const GfxRenderer&) { ++transfers; }
bool esp_ptr_in_drom(const void*) { return true; }
extern "C" void expectedSplash() {}
using XpSplashReplay = void (*)();
struct BootSplashPresentation { static constexpr auto replay = expectedSplash; };
struct PresentationSource {
  void (*replay)() = nullptr;
  void withPresentationRows(void (*use)(void*,PresentationRows&), void* ctx) const {
    ++borrows;
    if (!prepared) return;
    PresentationRows rows{nullptr, [](void*,const PopupRequest& op) {
      assert(held);
      if (admitted) op.refresh(renderer);
      return admitted;
    }};
    use(ctx,rows);
  }
} source;
struct GfxRenderer {
  const PresentationSource* navigationOrigin() const { event('N'); return hasOrigin ? &source : nullptr; }
  bool isDirectPresentation(const PresentationSource* origin, XpSplashReplay expected) const {
    return origin && origin->replay == expected;
  }
  void displayBuffer() const { assert(false); }
  const PresentationSource* presentationSource() const { return hasSource ? &source : nullptr; }
  const PresentationSource* displayedSource() const { return nullptr; }
} renderer;
struct OwnedPresentation { static bool from(const PresentationSource*) { return false; } };
struct BaseTheme { static Rect popupBounds(const GfxRenderer&,const char*) { return {1,2,3,4}; } };
struct ListBandPresentation {
  static bool showWhitePopup(const GfxRenderer&,const PopupRequest&) { ++whiteCalls; return false; }
};
struct PopupPresentation {
  static PopupPresentation* current(GfxRenderer&) { static PopupPresentation popup; event('C'); return overlay ? &popup : nullptr; }
  void clearWorkingCanvas() { event('W'); }
};
struct RenderLock {
  bool acquired = false;
  RenderLock() {
    assert(!owned);
    if (other) { trace('B'); other = false; }
    owned = acquired = true;
    event('L');
  }
  ~RenderLock() { if (acquired) { event('U'); owned = false; } }
  enum class Mode { Try };
  RenderLock(Mode) { assert(!held); }
  static bool heldByCaller() { trace('H'); return held; }
  bool ownsLock() const { return false; }
};
struct Display { bool usesBandPath() const { trace('Q'); return band; } } display;
extern "C" bool app_initialized() { return initialized; }
extern "C" uint32_t uses_band() { return display.usesBandPath(); }
extern "C" uint8_t caller_held() { return RenderLock::heldByCaller(); }
std::optional<RenderLock> guard;
extern "C" void acquire() { guard.emplace(); }
extern "C" void release() { guard.reset(); }
extern "C" void index_complete();
extern "C" bool restore_navigation();
bool restorePopupUnderlay(GfxRenderer&, const PresentationSource* origin) {
  assert(origin == &source);
  event('I');
  if (installed) { event('F'); event('P'); }
  return installed;
}
bool presentTransientPopup(GfxRenderer&,const PopupRequest&) { ++transient; return false; }
@POPUP@
int main() {
#ifdef CANDIDATE
  index_complete();
  assert(!restore_navigation() && events.empty());
#endif
  initialized = true;
  enum class Owner { Free, Caller, Other };
  enum class Background { None, Page, Splash };
  for (bool b : {false,true}) for (auto owner : {Owner::Free, Owner::Caller, Owner::Other})
  for (bool origin : {false,true}) for (auto background : {Background::None, Background::Page, Background::Splash})
  for (bool ok : {false,true}) {
    const bool h = owner == Owner::Caller;
    hasSource = background != Background::None;
    band=b; owned=held=h; hasOrigin=origin; splash=background == Background::Splash; installed=ok;
    source.replay = splash ? BootSplashPresentation::replay : nullptr;
    const auto locked = [=](std::string body) -> std::string {
      if (!b) return "Q";
      if (h) return "QH" + body;
      return (owner == Owner::Other ? "QHBL" : "QHL") + body + "U";
    };
    for (bool present : {false,true}) {
      events.clear();
      other = owner == Owner::Other;
      overlay = present;
      index_complete();
      assert(events==locked(present ? "CW" : "C") && owned==h);
      std::cout << events << '\n';
    }
    events.clear();
    other = owner == Owner::Other;
    assert(restore_navigation()==(b && (origin || splash) && ok));
    const auto restore = locked(!origin && !splash ? "N" : ok ? "NIFP" : "NI");
    assert(events==restore && owned==h);
    std::cout << events << '\n';
    events.clear();
    other = owner == Owner::Other;
    assert(!failed_retry());
    assert(events=="AFR"+restore+"X" && owned==h);
    std::cout << events << '\n';
  }
  for (bool b : {false,true}) for (bool h : {false,true})
  for (bool p : {false,true}) for (bool a : {false,true}) {
    band=b; held=h; prepared=p; admitted=a;
    XpUiRect box{};
    const uint8_t message[] = "loading";
    transfers=transient=whiteCalls=borrows=0;
#if FREEINK_BAND_ONLY
    assert(xp_native_popup_band(message,&box,0,nullptr)==b);
#else
    assert(xp_native_popup_band(message,&box,0,false,nullptr)==b);
    assert(xp_native_popup_band(message,&box,0,true,nullptr)==b);
    assert(whiteCalls==int(b && h));
#endif
    assert(transient==int(b && h && !(p && a)));
    assert(transfers==int(b && h && p && a));
    transfers=transient=whiteCalls=borrows=0;
    for (int step : {0,20,50}) {
#if FREEINK_BAND_ONLY
      assert(xp_native_popup_band(step ? nullptr : message,&box,step,&source)==(b && h && p && a));
#else
      assert(xp_native_popup_band(step ? nullptr : message,&box,step,false,&source)==(b && h && p && a));
#endif
      if (b) assert(box.x==1 && box.y==2 && box.w==3 && box.h==4);
    }
    assert(!transient && !whiteCalls);
    assert(borrows==(b && h ? 3 : 0));
    assert(transfers==(b && h && p && a ? 3 : 0));
  }
}
"""


def exercise(guards, *, source=None):
    candidate = source is None
    methods = ""
    if candidate:
        # The popup layer is Rust. replay_ownership/popup runs its text, and the native text stands for it here.
        methods = definition(theme("BaseTheme.cpp"), "bool drawSourcePopup(").replace(
            "drawSourcePopup(", "nativeLayer(") + """
extern "C" bool xp_popup_submit(const PopupRequest* request, const PresentationSource* provided, bool canvas) {
  assert(!canvas);
  return nativeLayer(renderer, *request, provided);
}
extern "C" void measured(int32_t* out) {
  const auto box = BaseTheme::popupBounds(renderer, "");
  out[0] = box.x, out[1] = box.y, out[2] = box.width, out[3] = box.height;
}
extern "C" void refresh_popup(void*) { refreshPopup(renderer); }
// Rust replaced the native entry. -1 means that the panel takes no bands.
extern "C" int32_t over_bands(const uint8_t* message, int32_t* bounds, int32_t percent, const void* viewer);
static bool xp_native_popup_band(const uint8_t* message, XpUiRect* box, int32_t percent, const void* viewer) {
  int32_t bounds[4]{box->x, box->y, box->w, box->h};
  const int32_t drawn = over_bands(message, bounds, percent, viewer);
  *box = {int16_t(bounds[0]), int16_t(bounds[1]), int16_t(bounds[2]), int16_t(bounds[3])};
  return viewer ? drawn == 1 : drawn >= 0;
}
extern "C" void clear_canvas() {
  if (auto* popup = PopupPresentation::current(renderer)) popup->clearWorkingCanvas();
}
"""
    else:
        methods += definition(source, "bool drawSourcePopup(") + "\n" + definition(
            source, 'extern "C" bool xp_native_popup_band(')
    signatures = ['extern "C" bool xp_native_restore_navigation(']
    if not candidate:
        signatures.append('extern "C" void xp_native_book_index_complete(')
    for signature in signatures:
        methods += "\n" + definition(guards, signature)
    with tempfile.TemporaryDirectory() as scratch:
        work = Path(scratch)
        executable = work / "popup"
        app = root / "rust/crates/xp-ffi/src/app"
        retry = definition((app / "epub/lifetime.rs").read_text(), "pub(super) fn entry_load_book(")
        (work / "entry.rs").write_text("impl Session {" + retry.replace('target_os = "none"', 'all()') + "}")
        if candidate:
            popup = (app / "popup.rs").read_text()
            (work / "popup.rs").write_text("\n".join(definition(popup, "pub(super) fn " + name + "(")
                                                      for name in ("book_index_complete", "restore_navigation"))
                                            + "\n" + definition(popup, "fn render_held("))
            (work / "over_bands.rs").write_text("\n".join(definition(popup, signature) for signature in (
                "pub(super) enum Place {", "unsafe fn place_label(", "pub(super) unsafe fn over_bands(")))
        fixture = Path(__file__).with_name("popup_guards.rs").read_text()
        (work / "guards.rs").write_text(fixture)
        obj = work / "guards.o"
        subprocess.run(["rustc", "--edition=2021", "--cfg", 'feature="display-uc8253"', "-O",
                        *(["--cfg", "candidate"] if candidate else []), "--crate-type=lib", "--emit=obj",
                        "-Cpanic=abort", work / "guards.rs", "-o", obj], check=True)
        subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20",
                        *(["-DCANDIDATE"] if candidate else []), f"-DFREEINK_BAND_ONLY={int(candidate)}", obj, "-x", "c++", "-", "-o", executable],
                       text=True, input=code.replace("@POPUP@", methods), check=True)
        return subprocess.check_output([executable])


expected = exercise(popup_parent(), source=theme("BaseTheme.cpp"))
# Every C3 image is band-only. Its white notice is Rust, see dictionary_ui/popup_recording.py.
actual = exercise((root / "src/components/PopupPresentation.cpp").read_text())
assert actual == expected
