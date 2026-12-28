"""Production adapter/family recovery, exactly-once hooks, and stale publication."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
SOURCE = Path(os.environ.get('XP_REJECTION_SOURCE_ROOT', ROOT))

def adapter(path):
    if 'KOReaderUiActivity' in path and SOURCE == ROOT:
        return ROOT / 'test/reader_children/native_oracle' / (path + '.txt')
    return SOURCE / path


def method(path, name):
    text = adapter(path).read_text()
    start = text.index(name)
    start = text.rfind('\n', 0, start) + 1
    end = text.index('{', start) + 1
    depth = 1
    while depth:
        depth += (text[end] == '{') - (text[end] == '}')
        end += 1
    return text[start:end]

code = r'''
#include "RustActivityAdapter.h"
#include "components/UiAppHelpers.h"
#include <xp_ui_koreader.h>
#include <xp_ui_catalog.h>
#include <xp_ui_updates.h>
#include <cassert>
#include <memory>
#include <functional>
#include <cstdio>
#define LOG_DBG(...) ((void)0)
#define tr(x) #x
struct KOReaderUiActivity:RustActivityAdapter {
 using RustActivityAdapter::RustActivityAdapter;
 XpKoState model{},painting{};const char* status="";
 Publication publication;bool sceneFailed=false,touchDispatched=false,buildOk=true;
 unsigned failures=0,activations=0,backs=0;uint8_t nextHits=0;
 void publish(XpKoPhase,XpKoMessage,uint8_t,const char*);
 void markReturn();void rustSceneFailed()override;void rustPublished()override;
 XpUiInterest rustInterest(uint32_t)const override;XpUiEffect updateRust(const XpUiInput&)override;
 void applyRustEffect(const XpUiEffect&)override;
 void cancelRejectedInput(const XpUiInput&)override;
 bool buildRustScene(XpUiScene& s)override {painting=model;s={};static XpUiInteraction hit{{0,0,100,100},1,0,1,1,0};s.interactions=&hit;s.interaction_count=1;s.generation=1;return buildOk;}
 Publication* rustPublication()override{return &publication;}
 void performEffect(const XpUiEffect& e){if(e.kind==XP_UI_ACTIVATE)++activations;if(e.kind==XP_UI_CANCEL)++backs;}
 bool rejected(){return rustSceneRejected();}
};
'''
for name in ['publish','markReturn','rustSceneFailed','rustInterest','updateRust','applyRustEffect']:
    body = method('src/activities/reader/KOReaderUiActivity.cpp', 'KOReaderUiActivity::'+name+'(')
    if name == 'rustSceneFailed':
        body = body.replace('{', '{ ++failures;', 1)
    code += '\n' + body
header = adapter('src/activities/reader/KOReaderUiActivity.h').read_text()
if 'void rustPublished() override {' in header:
    body = method('src/activities/reader/KOReaderUiActivity.h','void rustPublished() override')
    code += '\n' + body.replace('void rustPublished() override', 'void KOReaderUiActivity::rustPublished()')
else:
    code += '\n' + method('src/activities/reader/KOReaderUiActivity.cpp','KOReaderUiActivity::rustPublished(')
ko = adapter('src/activities/reader/KOReaderUiActivity.cpp').read_text()
if 'KOReaderUiActivity::cancelRejectedInput(' in ko:
    code += '\n' + method('src/activities/reader/KOReaderUiActivity.cpp','KOReaderUiActivity::cancelRejectedInput(')
else:
    code += '\nvoid KOReaderUiActivity::cancelRejectedInput(const XpUiInput& i){RustActivityAdapter::cancelRejectedInput(i);}'
code += r'''
template<class T> void gestures(T& a,GfxRenderer& r,MappedInputManager& i,bool touch) {
 i={};if(touch)i.touchFlags=XP_UI_TOUCH_PRESSED|XP_UI_TOUCH_HELD;
 else i.pressed=i.held=1u<<unsigned(MappedInputManager::Button::Confirm);
 a.loop();auto failures=a.failures;r.paintOk=false;a.render(RenderLock{});assert(a.rejected()&&a.failures==failures+1);
 a.loop();r.paintOk=true;a.render(RenderLock{});assert(!a.rejected());
 i={};if(touch)i.touchFlags=XP_UI_TOUCH_RELEASED;
 else i.released=1u<<unsigned(MappedInputManager::Button::Confirm);
 auto before=a.activations;a.loop();assert(a.activations==before);
 i={};if(touch)i.touchFlags=XP_UI_TOUCH_PRESSED|XP_UI_TOUCH_HELD;
 else i.pressed=i.held=1u<<unsigned(MappedInputManager::Button::Confirm);
 a.loop();i={};if(touch)i.touchFlags=XP_UI_TOUCH_RELEASED;
 else i.released=1u<<unsigned(MappedInputManager::Button::Confirm);
 a.loop();assert(a.activations==before+1);
}
int main(int argc,char**argv){
 const std::string mode=argc>1?argv[1]:"all";
 if(mode=="all"||mode=="gestures")for(bool touch:{false,true})for(bool published:{false,true}) {
  GfxRenderer r;r.finishRefresh=true;MappedInputManager i;
  i={};KOReaderUiActivity k("koreader",r,i);k.model.phase=XP_KO_RESULT;
  if(published)k.render(RenderLock{});
  gestures(k,r,i,touch);
 }
 puts("gate adoption passed");
}
'''
with tempfile.TemporaryDirectory(prefix='gate-adoption-') as tmp:
    p = Path(tmp)
    for name in ['RustActivityAdapter.h','RustActivityAdapter.cpp']:
        (p/name).write_text((SOURCE/'src/activities'/name).read_text())
    stub=(ROOT/'test/ui_runtime/stubs/Activity.h').read_text()
    stub=stub.replace('bool wasPressed(Button b)', 'bool hasTouch()const{return true;} bool wasScreenLongPress(int&,int&)const{return false;} bool wasPressed(Button b)')
    stub=stub.replace('getScreenWidth() const { return 600;', 'getScreenWidth() const { return 480;')
    (p/'Activity.h').write_text(stub)
    (p/'check.cpp').write_text(code)
    subprocess.run(['c++','-std=c++17', '-DXP_SD_FONT_CATALOG','-I'+str(p),'-I'+str(ROOT/'test/ui_runtime/stubs'),
                    '-I'+str(ROOT/'rust/crates/xp-ffi/include'),str(p/'check.cpp'),str(p/'RustActivityAdapter.cpp'),
                    str(ROOT/'test/cmake/xp_ffi_host.cpp'),sys.argv[1],'-o',str(p/'check')],check=True)
    subprocess.run([str(p/'check'),*sys.argv[2:]],check=True)
