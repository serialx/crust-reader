"""Apply once in a disposable ui_oracle checkout. No changes to device builds."""
from pathlib import Path
import re
import sys
def edit(file, old, new):
    file = Path(file)
    s = file.read_text()
    assert s.count(old)==1,(file,old,s.count(old))
    file.write_text(s.replace(old,new))
app='rust/crates/xp-ffi/src/app/mod.rs'
s=Path(app).read_text()
start=s.index('    fn freeze_sleep_background(')
end=s.index('\n    }',start)
body=s[start:end]
edit(app,body,body.replace(' {\n',' {\n        #[cfg(feature="ui-oracle")] unsafe { extern "C" {fn sl3_begin();} sl3_begin(); }\n',1)+'''
        #[cfg(feature="ui-oracle")] unsafe { extern "C" {fn sl3_exit();} sl3_exit(); }''')
with open('src/main.cpp','a') as f:
    f.write('''
#if CROSSPOINT_UI_ORACLE
unsigned sl3Phase;
extern "C" void sl3_begin() {
  sl3Phase = 1;
  LOG_INF("SL3","freeze");
}
extern "C" void sl3_exit() {
  sl3Phase = 2;
  LOG_INF("SL3","published");
  if (Storage.exists("/.crosspoint/sl3-exit.json")) {
    GUI.drawPopup(renderer, "SL3 replay");
    LOG_INF("SL3","exit popup delivered");
  }
  sl3Phase = 3;
}
#endif
''')
def mark(file, old, msg):
    path = Path(file)
    if not path.exists():return
    if old not in path.read_text():return
    edit(file,old,old+'\n#if CROSSPOINT_UI_ORACLE\n    if (::sl3Phase) LOG_INF("SL3","'+msg+' phase=%u",::sl3Phase);\n#endif')
    path.write_text('#include <Logging.h>\n#if CROSSPOINT_UI_ORACLE\nextern unsigned sl3Phase;\n#endif\n'+path.read_text())
# The name says what is drawn and not which file draws it, so that the log compares when a painter moves.
mark('src/components/themes/BaseTheme.cpp','          auto& update = *static_cast<Submission*>(raw);','popup visitor')
if sys.argv[1]=='parent':
    mark('src/activities/boot_sleep/SleepActivity.cpp','  auto* rows = static_cast<DetachedRows*>(owner);','sleep Replay')
else:
    with open("src/main.cpp","a") as f:
        f.write('\nextern "C" void sl3_replay(){LOG_INF("SL3","sleep Replay phase=%u",sl3Phase);}\n')
    key = '    let (Some(entry), Some(visit)) ='
    edit("rust/crates/xp-ffi/src/app/sleep_device/rows.rs",key,'    unsafe { extern "C" { fn sl3_replay(); } sl3_replay(); }\n'+key)
mark('src/components/ListBandPresentation.cpp' ,'    auto& frame = *static_cast<Frozen*>(raw);','L band')
mark('src/activities/reader/RustEpubResources.cpp','    auto& self = *static_cast<EpubPageRows*>(ctx);','E band')
pages=Path('rust/crates/xp-ffi/src/app/epub/render/pages.rs')
band='    unsafe fn band(&self, first: i32, count: i32) -> *const u8 {\n'
if pages.exists() and band in pages.read_text():  # Since step 40 Rust owns the frozen EPUB page.
    edit(pages,band,band+'        unsafe { extern "C" { fn sl3_page_band(); } sl3_page_band(); }\n')
    with open('src/main.cpp','a') as f:
        f.write('\nextern "C" void sl3_page_band(){if (sl3Phase) LOG_INF("SL3","E band phase=%u",sl3Phase);}\n')
mark('src/components/SimpleScreenPresentation.cpp','    auto& self = *static_cast<KeyboardReplay*>(raw);','K prepare')
mark('src/components/PopupPresentation.cpp','    static const uint8_t* band(void* raw, int first, int rows) {','popup band')
# Mark only the function that paints. scene/list/sleep_copy.rs and, up to step 44, keyboard/replay.rs and
# details/page/replay.rs hand each band to a painter that has a mark, so a mark there would count it twice.
# Rust painters that took over from the C++ list and popup painters (steps 40 to 45), under their names of each step.
app_rs=Path('rust/crates/xp-ffi/src/app')
used=set()
for file,function,name in [
        ('scene/list.rs','xp_list_frozen_band','l'),('scene/list/layered.rs','xp_layered_band','l'),
        ('scene/list/layered.rs','frozen_band','l'),
        ('epub/toolbar_bands/direct.rs','xp_toolbar_band','l'),
        ('scene/overlay.rs','xp_popup_layer_band','popup'),('scene/overlay.rs','xp_popup_visit','visitor')]:
    file=app_rs/file
    head=re.search(r'extern "C" fn '+function+r'\([^{;]*\{\n',file.read_text()) if file.exists() else None
    if head:
        edit(file,head[0],head[0]+'    extern "C" { fn sl3_'+name+'(); }\n    unsafe { sl3_'+name+'(); }\n')
        used.add(name)
with open('src/main.cpp','a') as f:
    for name,text in [('l','L band'),('popup','popup band'),('visitor','popup visitor')]:
        f.write('\nextern "C" void sl3_'+name+'(){if (sl3Phase) LOG_INF("SL3","'+text+' phase=%u",sl3Phase);}\n')
if 'l' not in used:
    sys.exit('No Rust list painter found: add its new name to instrument.py')
