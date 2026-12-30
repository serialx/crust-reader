"""Run the two original lambdas with a deterministic input manager and heap."""
from pathlib import Path
import subprocess

source = Path("test/notes/legacy/SelectionIo.cpp").read_text()
touch = source[source.index("[](XpUiSelectionInput*"):source.index(",\n    [](OptionPopup*")]
heap = source[source.index("[](size_t count)"):source.index(",\n};")]
prefix = """
#include <cstdio>
#include <cstdint>
#include <cstddef>
#include "ClippingStore.h"
struct XpUiSelectionInput {
  struct {int16_t touch_x,touch_y;} input;
  int held,tap,pressed;
};
struct HalMemory {
  struct Heap {size_t freeBytes,largestBlockBytes;};
  static Heap getDefaultHeap();
};
HalMemory::Heap snapshot;
HalMemory::Heap HalMemory::getDefaultHeap(){return snapshot;}
struct Manager {
  int bits;
  bool isScreenTouchHeld(int& x,int& y){x=-1;y=1;return bits&1;}
  bool wasScreenTapped(int& x,int& y){x=2;y=3;return bits&2;}
  bool wasScreenTouchPressed(int& x,int& y){x+=2;y+=3;return bits&4;}
} mappedInputManager;
"""
driver = r"""
int main(){
  for(int i=0;i<32;++i){
    mappedInputManager.bits=i;
    XpUiSelectionInput event{};
    touch(&event,i&8,i&16);
    printf("%d %d %d %d %d\n",event.input.touch_x,event.input.touch_y,event.held,event.tap,event.pressed);
  }
  for(size_t count=0;count<=65535;++count){
    for(size_t i=0;i<4;i++) {
      snapshot={5120+2*count+(i&1),4096+(i>>1)};
      putchar('0'+low(count));
    }
  }
}
"""
out = Path("build/notes")
out.mkdir(exist_ok=True, parents=True)
cpp = out / "selection.cpp"
cpp.write_text(prefix + f"auto touch={touch};\nauto low={heap};\n" + driver)
subprocess.run(["python3", "test/host_cxx.py", "c++", "-std=c++20", "-Isrc", cpp, "-o", out / "original"], check=True)
subprocess.run(["rustc", "--edition=2021", "test/notes/selection.rs", "-o", out / "selection"], check=True)
before = subprocess.check_output([out / "original"])
after = subprocess.check_output([out / "selection"])
assert before == after
assert before != after[:-1] + b"1"
print("32 input and 262144 heap cases matched")
