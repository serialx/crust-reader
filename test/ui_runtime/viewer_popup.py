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
from theme_oracle import theme

code = r"""
#include <cassert>
#include <cstdint>
#include <initializer_list>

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
struct PresentationSource {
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
  void displayBuffer() const { assert(false); }
  const PresentationSource* presentationSource() const { return &source; }
  const PresentationSource* displayedSource() const { return nullptr; }
} renderer;
struct OwnedPresentation { static bool from(const PresentationSource*) { return false; } };
struct BaseTheme { static Rect popupBounds(const GfxRenderer&,const char*) { return {1,2,3,4}; } };
struct ListBandPresentation {
  static bool showWhitePopup(const GfxRenderer&,const PopupRequest&) { ++whiteCalls; return false; }
};
struct RenderLock {
  enum class Mode { Try };
  RenderLock(Mode) {}
  static bool heldByCaller() { return held; }
  bool ownsLock() const { return false; }
};
struct Display { bool usesBandPath() const { return band; } } display;
bool restorePopupUnderlay(GfxRenderer&, const PresentationSource*) { assert(false); return false; }
bool presentTransientPopup(GfxRenderer&,const PopupRequest&) { ++transient; return false; }
@POPUP@
int main() {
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


def exercise(source):
    methods = definition(source, "bool drawSourcePopup(") + "\n" + definition(
        source, 'extern "C" bool xp_native_popup_band(')
    with tempfile.TemporaryDirectory() as scratch:
        executable = Path(scratch) / "popup"
        subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-x", "c++", "-", "-o", executable],
                       text=True, input=code.replace("@POPUP@", methods), check=True)
        subprocess.run([executable], check=True)


exercise(theme("BaseTheme.cpp"))
live = root / "src/components/themes/BaseTheme.cpp"
if live.exists():
    source = live.read_text()
    if "bool drawSourcePopup(" in source and "bool xp_native_popup_band(" in source:
        exercise(source)
