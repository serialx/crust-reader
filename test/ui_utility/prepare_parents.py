"""Compile production adapter/effect/delivery/suppression code with host-only leaves."""
from pathlib import Path
import sys
import shutil
repo = Path(__file__).resolve().parents[2]
out = Path(sys.argv[1]); out.mkdir(parents=True, exist_ok=True)
def method(path, signature):
    source = repo/'test/ui_utility/native_oracle'/(Path(path).name+'.txt') if path.startswith('src/activities/util/') else repo/path
    text = source.read_text(); start = text.index(signature); brace = text.index('{', start); level = 1; end = brace+1
    while level:
        level += (text[end] == '{') - (text[end] == '}'); end += 1
    return text[start:end]
for name in ['RustActivityAdapter.h','RustActivityAdapter.cpp']:
    shutil.copyfile(repo/'src/activities'/name,out/name)
shutil.copytree(repo/'test/ui_runtime/stubs',out,dirs_exist_ok=True)
shutil.copyfile(repo/'src/activities/ActivityResult.h',out/'ActivityResult.h')
h=out/'components/UiAppHelpers.h'; h.write_text(h.read_text().replace('touchAction(bool)', 'touchAction(bool = false)'))
s=(out/'Activity.h').read_text().replace('#include <xp_ui.h>','#include <xp_ui.h>\n#include "ActivityResult.h"')
s=s.replace('class MappedInputManager {','struct HalGPIO {bool wasReleased() const {return false;}};\nclass MappedInputManager {')
s=s.replace('uint8_t touchFlags = 0;', '''mutable uint16_t suppressedReleaseButtons=0;
  void suppressNextRelease(Button) const;
  bool consumeSuppressedRelease() const;
  bool mapButton(Button b,bool (HalGPIO::*)() const) const {return wasReleased(b);}
  uint8_t touchFlags = 0;''')
s=s.replace('void requestUpdate() {}','void requestUpdate(bool = false) {}').replace('virtual void loop() {}','virtual void onEnter() {}\n  virtual void loop() {}')
s=s.replace('virtual ~Activity() = default;', '''virtual ~Activity() = default;
  ActivityResult result;
  ActivityResultHandler resultHandler;
  bool finished=false;
  void finish(){finished=true;}
  void setResult(ActivityResult&& r){result=std::move(r);}''')
(out/'Activity.h').write_text(s)
s=(repo/'test/ui_utility/parents.cpp').read_text()
effects='\n'.join(method(p,sig) for p,sig in [
 ('src/activities/util/UtilityActivity.cpp','void UtilityActivity::onEnter('),
 ('src/activities/util/UtilityActivity.cpp','void UtilityActivity::applyUtilityEffect('),
 ('src/activities/util/IntervalSelectionActivity.cpp','void IntervalSelectionActivity::applyUtilityEffect('),
 ('test/runtime_input/parent/MappedInputManager.cpp','void MappedInputManager::suppressNextRelease('),
 ('test/runtime_input/parent/MappedInputManager.cpp','bool MappedInputManager::consumeSuppressedRelease(')])
s=s.replace('// PRODUCTION_EFFECTS',effects)
delivery=method('test/ui_runtime/native_oracle/ActivityManager.cpp.txt', '[](void* parent, const void* result)')
owner = method('test/ui_runtime/native_oracle/OwnedLegacyActivity.h.txt', 'struct OwnedLegacyActivity {') + ';\n'
unwrap = method('test/ui_runtime/native_oracle/OwnedLegacyActivity.h.txt', 'inline Activity* nativeActivity(')
s=s.replace('// RESULT_BRIDGE', owner + unwrap)
s=s.replace('// PRODUCTION_DELIVERY', 'auto callback = ' + delivery + ';\n  OwnedLegacyActivity owner{std::unique_ptr<Activity>(currentActivity)};\n  callback(&owner, &pendingResult);\n  owner.activity.release();')
(out/'parents.cpp').write_text(s)
