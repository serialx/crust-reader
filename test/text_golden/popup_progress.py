"""Compare XP_APP_TEST progress and the band requests of popup_progress with the frozen virtual."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

root = Path(sys.argv[1])
sys.path.insert(0, str(root / 'test'))
from theme_oracle import theme
sys.path.insert(0, str(root / 'test/reader_lifecycle'))
from test_popup_resource import definition, native_leaf

code = r"""
#include <algorithm>
#include <cassert>
#include <cstdint>
#include <iostream>
struct Rect { int x,y,width,height; };
struct XpUiRect { int16_t x,y,w,h; };
Rect rect(XpUiRect r) { return {r.x,r.y,r.w,r.h}; }
struct GfxRenderer {
  void drawRect(int x,int y,int w,int h,int stroke,bool color) const {
    std::cout << "outline " << x << ' ' << y << ' ' << w << ' ' << h << ' ' << stroke << ' ' << color;
  }
  void fillRect(int x,int y,int w,int h,bool color) const {
    std::cout << "fill " << x << ' ' << y << ' ' << w << ' ' << h << ' ' << color;
  }
  void displayWindow(int x,int y,int w,int h) const {
    std::cout << "window " << x << ' ' << y << ' ' << w << ' ' << h;
  }
} renderer;
auto* target = &renderer;
struct UITheme {
  int popupMarginX=8, popupMarginY=11, popupProgressBarHeight;
  bool popupProgressClampPercent, popupProgressDrawOutline;
  bool popupProgressOutlineInverted=false, popupProgressFillInverted=true;
  static UITheme& getInstance(){ static UITheme t; return t; }
  const UITheme& getMetrics() const { return *this; }
};
struct Display { bool band; bool usesBandPath() const {return band;} } display;
struct PopupRequest { const char* message; Rect bounds; int progress; void (*refresh)(const GfxRenderer&); };
void refreshPopup(const GfxRenderer&) { std::cout << "Fast"; }
bool admit;
bool drawSourcePopup(const GfxRenderer& r,const PopupRequest& op) {
  assert(!op.message && &r==target && op.refresh==refreshPopup);
  auto [x,y,w,h]=op.bounds;
  std::cout << "band " << x << ' ' << y << ' ' << w << ' ' << h << ' ' << op.progress;
  if (admit) op.refresh(r);
  return admit;
}
struct BaseTheme {
  static Rect paintPopupProgress(const GfxRenderer&,const Rect&,int);
  void fillPopupProgress(const GfxRenderer&,const Rect&,int) const;
} GUI;
@METHODS@
int main() {
  auto& m=UITheme::getInstance();
  for(bool band:{false,true}) for(bool ok:{false,true}) for(bool clamp:{false,true})
  for(int height:{0,5}) for(int16_t width:{16,217}) for(int p:{-1,0,1,99,100,101}) {
    display.band=band;
    admit=ok;
    m.popupProgressBarHeight=height;
    m.popupProgressClampPercent=m.popupProgressDrawOutline=clamp;
    observe({7,13,width,39},p);
    std::cout << '\n';
  }
}
"""


def run(source, method, adapter):
    methods = definition(source, 'Rect BaseTheme::paintPopupProgress(') + '\n'
    if method:
        methods += definition(source, method)
    with tempfile.TemporaryDirectory() as tmp:
        exe = Path(tmp) / 'progress'
        subprocess.run([os.environ.get('CXX', 'c++'), '-std=c++20', '-DXP_APP_TEST',
                        '-DFREEINK_DRIVER_UC8253_X3=1', '-DCONFIG_IDF_TARGET_ESP32C3=1',
                        '-x', 'c++', '-', '-o', exe], check=True, text=True,
                       input=code.replace('@METHODS@', methods + '\nauto observe = ' + adapter + ';'))
        return subprocess.check_output([exe]).splitlines()


old = 'void BaseTheme::fillPopupProgress('
expected = run(theme('BaseTheme.cpp'), old,
               '[](XpUiRect bounds, int32_t percent) { GUI.fillPopupProgress(*target, rect(bounds), percent); }')
live = (root / 'src/components/themes/BaseTheme.cpp').read_text()
adapter = native_leaf((root / 'test/home_ui/app1/RustAppResources.cpp.txt').read_text(), 'popup_progress')
actual = run(live, None, adapter)
buffered, bands = expected[:96], expected[96:]
assert len(bands) == 96 and all(row.startswith(b'band ') for row in bands)
# The app-test callback is the buffered path only. No image with that callback takes bands.
assert actual[:96] == buffered

# The app-test callback owns observation. Do not route the test through the
# shipping refresh fallback, even for an empty box or a signed percentage.
popup = (root / 'rust/crates/xp-ffi/src/app/popup.rs').read_text()
observer = r"""
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect { x:i16, y:i16, w:i16, h:i16 }
struct Resources { popup_progress: unsafe extern "C" fn(Rect, i32) }
impl Resources { @PROGRESS@ }
thread_local! {
    static SEEN: std::cell::RefCell<Vec<(Rect, i32)>> = const { std::cell::RefCell::new(Vec::new()) };
}
unsafe extern "C" fn observe(rect: Rect, percent: i32) {
    SEEN.with(|events| events.borrow_mut().push((rect, percent)));
}
fn main() {
    let resources = Resources { popup_progress: observe };
    for w in [0, 217] {
        let rect = Rect { x: 7, y: 13, w, h: 39 };
        for p in [-1, 0, 1, 99, 100, 101] {
            unsafe { resources.popup_progress(rect, p) }
            SEEN.with(|events| assert_eq!(events.take(), [(rect, p)]));
        }
    }
}
""".replace('@PROGRESS@', definition(popup, '    pub unsafe fn popup_progress('))
with tempfile.TemporaryDirectory() as tmp:
    exe = Path(tmp) / 'observer'
    subprocess.run(['rustc', '--edition=2021', '--cfg', 'feature="app-test"', '-', '-o', exe],
                   input=observer, text=True, check=True)
    subprocess.run([exe], check=True)

# The shipping path asks the popup layer first. A refused bar is not drawn another way.
shipping = r"""
#[derive(Clone, Copy)]
struct Rect { x: i16, y: i16, w: i16, h: i16 }
#[derive(Default)]
struct Facts;
enum Place { Shown }
static mut DRAWN: Option<bool> = None;
unsafe fn over_bands(message: *const u8, b: &mut [i32; 4], percent: i32, place: Place) -> Option<bool> {
    let Place::Shown = place;
    assert!(message.is_null());
    if DRAWN.is_some() {
        print!("band {} {} {} {} {percent}", b[0], b[1], b[2], b[3]);
    }
    if DRAWN == Some(true) { print!("Fast"); }
    DRAWN
}
unsafe fn target() -> ((), bool) { ((), false) }
unsafe fn progress(_: &Facts, _: Rect, _: i32, _: &()) { print!("buffered "); }
mod xp_ui { pub mod scene { pub enum Refresh { Fast = 1 } } }
struct Resources { popup_facts: unsafe fn(&mut Facts), refresh: unsafe fn(u8) }
use core::ptr;
impl Resources { @PROGRESS@ }
fn main() {
    let resources = Resources { popup_facts: |_| (), refresh: |kind| { assert_eq!(kind, 1); print!("refresh") } };
    for drawn in [Some(false), Some(true), None] {
        unsafe { DRAWN = drawn }
        for _ in 0..4 { for w in [16, 217] { for p in [-1, 0, 1, 99, 100, 101] {
            unsafe { resources.popup_progress(Rect { x: 7, y: 13, w, h: 39 }, p) }
            println!();
        } } }
    }
}
""".replace('@PROGRESS@', definition(popup, '    pub unsafe fn popup_progress(').replace('target_os = "none"', 'all()'))
with tempfile.TemporaryDirectory() as tmp:
    exe = Path(tmp) / 'shipping'
    subprocess.run(['rustc', '--edition=2021', '--cfg', 'feature="display-uc8253"', '-', '-o', exe],
                   input=shipping, text=True, check=True)
    rows = subprocess.check_output([exe]).splitlines()
assert rows[:96] == bands and rows[96:] == [b'buffered refresh'] * 48
