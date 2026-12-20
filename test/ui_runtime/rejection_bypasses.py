"""Fault tests for native remap actions that bypass adapter updateRust."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile
ROOT=Path(__file__).resolve().parents[2]
SOURCE=Path(os.environ.get('XP_REJECTION_SOURCE_ROOT',ROOT))

def method(path,signature):
    s=(SOURCE/path).read_text();a=s.index(signature);b=s.index('{',a)+1;depth=1
    while depth:
        depth+=(s[b]=='{')-(s[b]=='}');b+=1
    return s[a:b]

code=r'''
#include "RustActivityAdapter.h"
#include <xp_ui_settings.h>
#include <cassert>
struct CrossPointSettings { enum {FRONT_HW_BACK,FRONT_HW_CONFIRM,FRONT_HW_LEFT,FRONT_HW_RIGHT}; };
struct Settings {
 int frontButtonBack=0,frontButtonConfirm=1,frontButtonLeft=2,frontButtonRight=3;
 unsigned writes=0;
 void saveToFile(){++writes;}
} SETTINGS;
class SettingsUiActivity:public RustActivityAdapter {
 public:
 using RustActivityAdapter::RustActivityAdapter;
 bool buildOk=true;
 bool storage=true;
 unsigned finished=0;
 bool hasUiStorage() const{return storage;}
 void finish(){++finished;}
 void selectIndex(int){}
 int selectedIndex(){return 0;}
 bool buildRustScene(XpUiScene&) override{return buildOk;}
 void applyRustEffect(const XpUiEffect& effect) override{if(effect.kind==XP_UI_CANCEL)finish();}
};
class ButtonRemapActivity:public SettingsUiActivity {
 public:
 using SettingsUiActivity::SettingsUiActivity;
 XpUiSettingsRemap remap{};
 void loop() override;
 void cancelRejectedInput(const XpUiInput&) override;
};
'''
code+=method('test/ui_settings/native_oracle/ButtonRemapActivity.cpp.txt','void ButtonRemapActivity::loop()')
inline=method('test/ui_settings/native_oracle/ButtonRemapActivity.h.txt','  void cancelRejectedInput(')
code+=inline.replace('  void cancelRejectedInput(', 'void ButtonRemapActivity::cancelRejectedInput(').replace(' override','')
code+=r'''
int main(){
 for(bool first:{false,true})for(bool buildFailure:{false,true}){
  GfxRenderer renderer;MappedInputManager input;
  ButtonRemapActivity remap("remap",renderer,input);
  xp_ui_settings_remap_init(&remap.remap);
  const auto paint=[&](auto& a){RenderLock lock;a.render(std::move(lock));};
  if(first)paint(remap);
  remap.buildOk=!buildFailure;renderer.paintOk=buildFailure;paint(remap);
  unsigned writes=SETTINGS.writes;
  for(int raw=0;raw<4;++raw){input.rawPressed=raw;remap.loop();}
  input.pressed=1u<<unsigned(MappedInputManager::Button::Up);remap.loop();
  assert(SETTINGS.writes==writes && remap.remap.step==0 && remap.finished==0);
  input.pressed=1u<<unsigned(MappedInputManager::Button::Back);remap.loop();
  assert(remap.finished==0);
  input.pressed=1u<<unsigned(MappedInputManager::Button::Down);remap.loop();
  assert(remap.finished==1 && SETTINGS.writes==writes);
  input={};remap.buildOk=renderer.paintOk=true;paint(remap);
  input.pressed=1u<<unsigned(MappedInputManager::Button::Up);remap.loop();
  assert(SETTINGS.writes==writes);
  input={};input.released=1u<<unsigned(MappedInputManager::Button::Up);remap.loop();
  assert(SETTINGS.writes==writes+1);
 }
}
'''
with tempfile.TemporaryDirectory() as directory:
    out=Path(directory);(out/'bypass.cpp').write_text(code)
    for name in ['RustActivityAdapter.h','RustActivityAdapter.cpp']:
        (out/name).write_bytes((SOURCE/'src/activities'/name).read_bytes())
    subprocess.run(['c++','-std=c++20', '-DXP_SD_FONT_CATALOG','-pthread','-UNDEBUG','-I'+str(out),'-I'+str(ROOT/'test/ui_runtime/stubs'),
                    '-I'+str(ROOT/'rust/crates/xp-ffi/include'),str(out/'bypass.cpp'),str(out/'RustActivityAdapter.cpp'),
                    str(ROOT/'test/cmake/xp_ffi_host.cpp'),sys.argv[1],'-o',str(out/'bypass')],check=True)
    subprocess.run([str(out/'bypass')],check=True,timeout=30)
print('Native remap failure/recovery paths pass')
