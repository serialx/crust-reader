import prepare_wifi_parent
"""Exercise current custom renderers and the frozen native Wi-Fi predecessor."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
SOURCE = Path(os.environ.get("XP_REJECTION_SOURCE_ROOT", ROOT))


def method(family, name):
    path = (SOURCE / "test/web_wire/legacy" if family in ("CalibreConnectActivity","CrossPointWebServerActivity") else SOURCE) / "src/activities/network" / (family + ".cpp")
    source = prepare_wifi_parent.source(SOURCE) if family == "WifiSelectionActivity" else path.read_text()
    marker = family + "::" + name + "("
    if marker not in source:
        return ""
    start = source.rfind("\n", 0, source.index(marker)) + 1
    end = source.index("{", start) + 1
    depth = 1
    while depth:
        depth += (source[end] == "{") - (source[end] == "}")
        end += 1
    return source[start:end]


code = r'''
#include "RustActivityAdapter.h"
struct {unsigned visit() const {return 1;}} activityManager;
struct UITheme {
 static UITheme getInstance(){return {};}
 UITheme getMetrics()const{return {};}
 int topPadding=0,headerHeight=20,tabBarHeight=20,verticalSpacing=5;
};
constexpr int UI_10_FONT_ID=0,UI_12_FONT_ID=1;

#include "wifi_legacy.h"
#include <cassert>
#include <cstdio>
#include <memory>
#include <optional>
#include <string>
struct Base:RustActivityAdapter {
 using RustActivityAdapter::RustActivityAdapter;
 using RustActivityAdapter::rustSceneCurrent;
 struct ResourceLock {template<class T>ResourceLock(T&){} void release(){}};
 bool buildOk=true; unsigned failures=0,activations=0;
 XpUiInterest rustInterest(uint32_t)const override{XpUiInterest x{};x.pressed=x.released=XP_UI_CONFIRM;return x;}
 XpUiEffect updateRust(const XpUiInput& i)override{return XpUiEffect{0,static_cast<uint8_t>((i.released&XP_UI_CONFIRM)?XP_UI_ACTIVATE:0),0,{0,0}};}
 void applyRustEffect(const XpUiEffect& e)override{if(e.kind==XP_UI_ACTIVATE)++activations;}
 bool rejected()const{return rustSceneRejected();}
 void reject(){rejectRustScene();}
 void publish(){publishRustScene({});}
 bool buildRustScene(XpUiScene& s)override{s.command_count=1;return buildOk;}
 void rustSceneFailed()override{++failures;}
};
struct WifiSelectionActivity:Base {
 using Base::Base;
 XpUiWifiState model{},renderingState{};XpUiListState next{};XpUiWifiHits hits{},nextHits{};
 bool routingReady=false,sceneFailed=false,suppressedTouch=false,sampledTouch=false;
 uint32_t suppressedButtons=0,sampledHeld=0;
 bool paintingRows=false,retireRequested=false;uint16_t rowCapacity=0;
 std::unique_ptr<int[]>visibleRows;
 std::optional<int>promptLabel,paintingIp,paintingSsid;
 Publication publication;Publication* rustPublication()override{return &publication;}
 void render(RenderLock&&)override;
 void rustSceneFailed()override;void rustPublished()override;
 // WIFI_CURRENT
};
struct CalibreConnectActivity:Base {
 using Base::Base;XpUiCalibreState model{},renderingState{};
 unsigned serverScreenVisit=0;
 std::string paintingUploadLabel;
 void render(RenderLock&&)override;
 // CALIBRE_CURRENT
};
struct CrossPointWebServerActivity:Base {
 using Base::Base;XpUiWebState model{},renderingState{};
 std::optional<int>alternateUrl,primaryUrl,wifiConfig;
 void render(RenderLock&&)override;
 // WEB_CURRENT
};
struct UsbDriveActivity:Base {
 using Base::Base;XpUiUsbState model{},renderingState{};
 // USB_CURRENT
};
'''

families = ["WifiSelectionActivity", "CalibreConnectActivity", "CrossPointWebServerActivity",
            "UsbDriveActivity"]
for family, tag in zip(families, ["WIFI", "CALIBRE", "WEB", "USB"]):
    current = method(family, "rustSceneCurrent")
    code = code.replace("// " + tag + "_CURRENT", "bool rustSceneCurrent()const override;" if current else "")
    code += current + "\n"
    if family in families[:3]:
        code += method(family, "render") + "\n"
    if family == families[0]:
        code += method(family, "rustSceneFailed").replace("{", "{++failures;", 1) + "\n"
        code += method(family, "rustPublished") + "\n"

code += r'''
template<class T>void failure(GfxRenderer& r,MappedInputManager& i){
 for(bool build:{false,true}){
  T a("network",r,i);a.buildOk=!build;r.paintOk=build;
  a.render(RenderLock{});assert(a.rejected()&&a.failures==1);
  a.buildOk=r.paintOk=true;a.render(RenderLock{});assert(!a.rejected());
 }
}
template<class T,class Change>void stale(T& a,MappedInputManager& i,Change change){
 i={};a.publish();assert(!a.rejected());
 i.held=i.pressed=1u<<unsigned(MappedInputManager::Button::Confirm);a.loop();
 change(true);assert(!a.rustSceneCurrent());a.publish();assert(!a.rejected());
 i={};i.released=1u<<unsigned(MappedInputManager::Button::Confirm);a.loop();assert(a.activations==1);
 i={};i.held=i.pressed=1u<<unsigned(MappedInputManager::Button::Confirm);a.loop();
 a.reject();a.publish();assert(a.rejected());
 change(false);a.publish();assert(!a.rejected());
 i={};i.released=1u<<unsigned(MappedInputManager::Button::Confirm);a.loop();assert(a.activations==1);
 i={};i.held=i.pressed=1u<<unsigned(MappedInputManager::Button::Confirm);a.loop();
 i={};i.released=1u<<unsigned(MappedInputManager::Button::Confirm);a.loop();assert(a.activations==2);

}
int main(int argc,char**argv){
 assert(argc==2);GfxRenderer r;r.finishRefresh=true;MappedInputManager i;
 const std::string which=argv[1];
 if(which=="wifi-failure")failure<WifiSelectionActivity>(r,i);
 if(which=="calibre-failure")failure<CalibreConnectActivity>(r,i);
 if(which=="web-failure")failure<CrossPointWebServerActivity>(r,i);
 if(which=="wifi-stale"){
  for(int kind:{0,1,2}){WifiSelectionActivity a("wifi",r,i);
   stale(a,i,[&](bool old){if(kind==0)a.model.phase=old;else if(kind==1)a.model.generation=old;else a.model.count=old;});}
 }
 if(which=="calibre-stale"){CalibreConnectActivity a("calibre",r,i);stale(a,i,[&](bool old){a.model.phase=old;});}
 if(which=="web-stale"){CrossPointWebServerActivity a("web",r,i);stale(a,i,[&](bool old){a.model.phase=old;});}
 if(which=="usb-stale"){UsbDriveActivity a("usb",r,i);stale(a,i,[&](bool old){a.model.preparing=old;});}
 puts(argv[1]);
}
'''

with tempfile.TemporaryDirectory(prefix="network-gate-") as directory:
    out = Path(directory)
    for name in ["RustActivityAdapter.h", "RustActivityAdapter.cpp"]:
        (out / name).write_text((SOURCE / "src/activities" / name).read_text())
    stub = (ROOT / "test/ui_runtime/stubs/Activity.h").read_text().replace(
        "void displayBuffer(HalDisplay::RefreshMode)",
        "void displayBuffer(HalDisplay::RefreshMode = HalDisplay::FAST_REFRESH)")
    (out / "Activity.h").write_text(stub)
    (out / "check.cpp").write_text(code)
    subprocess.run(["c++", "-std=c++20", "-DXP_SD_FONT_CATALOG", "-pthread", "-I" + str(out),
                    "-I" + str(ROOT / "test/ui_runtime/stubs"),
                    "-I" + str(ROOT / "rust/crates/xp-ffi/include"),
                    "-I" + str(ROOT / "test/ui_network"),
                    str(out / "check.cpp"), str(out / "RustActivityAdapter.cpp"),
                    str(ROOT / "test/cmake/xp_ffi_host.cpp"), sys.argv[1], "-o", str(out / "check")], check=True)
    failed = []
    for case in sys.argv[2:]:
        result = subprocess.run([str(out / "check"), case])
        print(case, result.returncode, flush=True)
        if result.returncode:
            failed.append(case)
    if failed:
        raise SystemExit("Failed: " + ", ".join(failed))
