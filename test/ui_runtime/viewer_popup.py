"""Only the viewer observes admission failures from the popup band."""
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
#include <string>
std::string events;
bool owned, hasOrigin, splash, installed, other, overlay;
extern "C" bool failed_retry();
extern "C" void trace(uint8_t c) { events += c; }
void event(char c) { assert(owned); events += c; }

struct Rect { int x, y, width, height; };
struct XpUiRect { int16_t x, y, w, h; };
struct GfxRenderer;
extern GfxRenderer renderer;
struct PopupRequest { const char* message; Rect bounds; int progress; void (*refresh)(const GfxRenderer&); };
struct PresentationRows { void* owner; bool (*popup)(void*, const PopupRequest&); };
bool held, admitted, prepared, band;
int transfers, transient, whiteCalls, borrows;
void refreshPopup(const GfxRenderer&) { ++transfers; }
bool esp_ptr_in_drom(const void*) { return true; }
struct BootSplashPresentation { static void replay() {} };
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
  void displayBuffer() const { assert(false); }
  const PresentationSource* presentationSource() const { return &source; }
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
  RenderLock() { assert(!owned); if (other) { trace('B'); other = false; } owned = acquired = true; event('L'); }
  ~RenderLock() { if (acquired) { event('U'); owned = false; } }
  enum class Mode { Try };
  RenderLock(Mode) { assert(!held); }
  static bool heldByCaller() { trace('H'); return held; }
  bool ownsLock() const { return false; }
};
struct Display { bool usesBandPath() const { trace('Q'); return band; } } display;
bool restorePopupUnderlay(GfxRenderer&, const PresentationSource* origin) {
  assert(origin == &source);
  event('I');
  if (installed) { event('F'); event('P'); }
  return installed;
}
bool presentTransientPopup(GfxRenderer&,const PopupRequest&) { ++transient; return false; }
@POPUP@
int main() {
  for (bool b : {false,true}) for (int owner : {0,1,2})
  for (bool origin : {false,true}) for (bool boot : {false,true}) for (bool ok : {false,true}) {
    const bool h = owner == 1;
    band=b; owned=held=h; hasOrigin=origin; splash=boot; installed=ok;
    source.replay = splash ? BootSplashPresentation::replay : nullptr;
    const auto locked = [=](std::string body) -> std::string {
      if (!b) return "Q";
      if (h) return "QH" + body;
      return (owner == 2 ? "QHBL" : "QHL") + body + "U";
    };
    for (bool present : {false,true}) {
      events.clear();
      other = owner == 2;
      overlay = present;
      xp_native_book_index_complete();
      assert(events==locked(present ? "CW" : "C") && owned==h);
      std::cout << events << '\n';
    }
    events.clear();
    other = owner == 2;
    assert(xp_native_restore_navigation()==(b && (origin || boot) && ok));
    const auto restore = locked(!origin && !boot ? "N" : ok ? "NIFP" : "NI");
    assert(events==restore && owned==h);
    std::cout << events << '\n';
    events.clear();
    other = owner == 2;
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
    assert(xp_native_popup_band(message,&box,0,false,nullptr)==b);
    assert(xp_native_popup_band(message,&box,0,true,nullptr)==b);
    assert(whiteCalls==int(b && h));
    assert(transient==int(b && h && !(p && a)));
    assert(transfers==int(b && h && p && a));
    transfers=transient=whiteCalls=borrows=0;
    for (int step : {0,20,50}) {
      assert(xp_native_popup_band(step ? nullptr : message,&box,step,false,&source)==(b && h && p && a));
      if (b) assert(box.x==1 && box.y==2 && box.w==3 && box.h==4);
    }
    assert(!transient && !whiteCalls);
    assert(borrows==(b && h ? 3 : 0));
    assert(transfers==(b && h && p && a ? 3 : 0));
  }
}
"""


def exercise(source, guards):
    methods = definition(source, "bool drawSourcePopup(") + "\n" + definition(
        source, 'extern "C" bool xp_native_popup_band(')
    for signature in ('extern "C" void xp_native_book_index_complete(', 'extern "C" bool xp_native_restore_navigation('):
        methods += "\n" + definition(guards, signature)
    with tempfile.TemporaryDirectory() as scratch:
        work = Path(scratch)
        executable = work / "popup"
        app = root / "rust/crates/xp-ffi/src/app"
        retry = definition((app / "epub/lifetime.rs").read_text(), "pub(super) fn entry_load_book(")
        (work / "entry.rs").write_text("impl Session {" + retry.replace('target_os = "none"', 'all()') + "}")
        fixture = Path(__file__).with_name("popup_guards.rs").read_text()
        (work / "guards.rs").write_text(fixture)
        obj = work / "guards.o"
        subprocess.run(["rustc", "--edition=2021", "--cfg", 'feature="display-uc8253"', "-O",
                        "--crate-type=lib", "--emit=obj", work / "guards.rs", "-o", obj], check=True)
        subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", obj, "-x", "c++", "-", "-o", executable],
                       text=True, input=code.replace("@POPUP@", methods), check=True)
        return subprocess.check_output([executable])


expected = exercise(theme("BaseTheme.cpp"), popup_parent())
components = root / "src/components"
actual = exercise((components / "themes/BaseTheme.cpp").read_text(), (components / "PopupPresentation.cpp").read_text())
assert actual == expected
