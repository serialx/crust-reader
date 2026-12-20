"""Frozen native contracts: source data only, never compiler/include inputs."""
from pathlib import Path
import hashlib
import json
import re

HERE = Path(__file__).resolve().parent
ORACLES = HERE / 'native_oracle'
manifest = json.loads((ORACLES / 'manifest.json').read_text())
texts = {}
for row in manifest['inputs']:
    data = (ORACLES / row['file']).read_bytes()
    assert len(data) == row['bytes']
    assert hashlib.sha256(data).hexdigest() == row['sha256']
    assert row['consumers'] and all((HERE / x).is_file() for x in row['consumers'])
    texts[row['file'].removesuffix('.txt')] = data.decode()
assert set(p.name for p in ORACLES.glob('*.txt')) == {r['file'] for r in manifest['inputs']}
base = texts['UtilityActivity.cpp']
assert 'commandCapacity * sizeof(XpUiCommand) + 2 * hitCapacity * sizeof(XpUiInteraction)' in base
assert base.index('arena = makeUniqueNoThrow') < base.index('xp_ui_utility_init') < base.index('requestUpdate(')
assert base.index('arena.reset()') < base.index('  Activity::onExit();')
assert 'buildHits ^= 1' in base
assert 'result.isCancelled = true;' in base and 'setResult(ActivityResult{});' in base
assert 'const uint16_t commands, const uint16_t hits' in base
assert 'Publication publication{};' in texts['UtilityActivity.h']
assert 'std::unique_ptr<uint8_t[]> arena;' in texts['UtilityActivity.h']
for name, commands, hits in [('Confirmation', 10, 3), ('IntervalSelection', 18, 5)]:
    text = texts[name + 'Activity.cpp']
    assert re.search(r'XP_UI_UTILITY_\w+,\s*' + str(commands) + r',\s*' + str(hits) + r'\)', text)
    assert 'public UtilityActivity' in texts[name + 'Activity.h']
assert 'std::string heading, body, cancelLabel, confirmLabel;' in texts['ConfirmationActivity.h']
assert 'cancelLabel.empty() ? tr(STR_CANCEL)' in texts['ConfirmationActivity.cpp']
assert 'confirmLabel.empty() ? tr(STR_CONFIRM)' in texts['ConfirmationActivity.cpp']
assert 'char readout[64]{}, hints[2][64]{}, minText[32]{}, maxText[32]{};' in texts['IntervalSelectionActivity.h']
assert 'IntervalResult{static_cast<uint32_t>(effect.navigation.value)}' in texts['IntervalSelectionActivity.cpp']
assert 'char stepText[24];' in texts['IntervalSelectionActivity.cpp']
message = texts['FullScreenMessageActivity.cpp']
assert 'XpUiCommand commands[2]{};' in message
assert 'paintRustScene(scene);' in message and 'finish()' not in message
assert 'void loop() override {}' in texts['FullScreenMessageActivity.h']
assert 'void render(RenderLock&&) override {}' in texts['FullScreenMessageActivity.h']
assert ': RustActivityAdapter("FullScreenMessage"' in texts['FullScreenMessageActivity.h']
cmake = (HERE / 'CMakeLists.txt').read_text()
assert not re.search(r'(?:include_directories|add_executable|add_library)[^)]*native_oracle', cmake, re.S)
print(f"{len(manifest['inputs'])} native contracts, {sum(row['bytes'] for row in manifest['inputs'])} frozen bytes")

# Execute the frozen native interception and the current scalar projection. Unrelated
# hardware and constructors are replaced by counted objects, never screen policy.
import subprocess
import tempfile
ROOT = HERE.parents[1]
def method(path, signature):
    source = (ROOT / path).read_text()
    start = source.index(signature)
    brace = source.index('{', start)
    end, depth = brace + 1, 1
    while depth:
        depth += (source[end] == '{') - (source[end] == '}')
        end += 1
    return source[start:end]
projection = method('test/ui_runtime/native_oracle/DialogActivity.cpp.txt', 'void xp_dialog_deliver(')
push = method('test/ui_utility/native_oracle/DialogPush.cpp.txt', 'void Activity::startActivityForResult(std::unique_ptr<DialogActivity>')
source = r'''#include <cassert>
#include <memory>
#include <string>
#include <xp_dialog.h>
#include "ActivityResult.h"
int destroyed=0, pushed=0, delivered=0, cancelled=0;
bool accept=true;
struct DialogActivity {
  std::string name;
  explicit DialogActivity(const char* n):name(n){}
  ~DialogActivity(){++destroyed;}
  XpDialogLaunch launch() const { return {.kind=XP_DIALOG_INTERVAL,.name={reinterpret_cast<const uint8_t*>(name.data()),name.size()}}; }
};
struct Activity {
  ActivityResultHandler resultHandler;
  void startActivityForResult(std::unique_ptr<DialogActivity>,ActivityResultHandler);
};
void cancelRejectedDialog(Activity&, ActivityResultHandler&){assert(destroyed==pushed);++cancelled;}
extern "C" uint8_t xp_app_dialog_push(const XpDialogLaunch* p){
  assert(p->name.len && destroyed==pushed);++pushed;
  return accept?XP_DIALOG_ACCEPTED:XP_DIALOG_REJECTED;
}
// PUSH
extern "C" {
// PROJECTION
}
int main(){
 Activity m;
 for(const char* name:{"SleepTimeoutInterval","custom interval","KeyboardEntry"}) {
  for(bool success:{false,true}) {
   accept=success;int old=destroyed, calls=pushed, previous=cancelled;
   m.startActivityForResult(std::make_unique<DialogActivity>(name),nullptr);
   assert(pushed==calls+1 && destroyed==old+1 && cancelled==previous+!success);
  }
 }
 int calls=pushed;m.startActivityForResult(nullptr,nullptr);assert(pushed==calls);
 XpAppLegacy services{};
 services.deliver_result=[](void* p,const void* raw){
  const auto& r=*static_cast<const ActivityResult*>(raw);
  const unsigned kind=*static_cast<unsigned*>(p);
  assert(r.isCancelled==(kind==0));
  if(kind==2)assert(std::get<IntervalResult>(r.data).value==UINT32_MAX);
  else assert(std::holds_alternative<std::monostate>(r.data));
  ++delivered;
 };
 for(unsigned kind=0;kind<4;++kind)xp_dialog_deliver(&services,&kind,kind,UINT32_MAX);
 assert(delivered==4);
}
'''
source = source.replace('// PUSH', push).replace('// PROJECTION', projection)
with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp)
    (path / 'native.cpp').write_text(source)
    subprocess.run(['c++', '-std=c++20', '-DXP_APP_TEST', '-I'+str(ROOT/'test/sdfont_legacy/abi'), '-UNDEBUG', '-I'+str(ROOT/'src/activities'),
                    '-I'+str(ROOT/'rust/crates/xp-ffi/include'), str(path/'native.cpp'),
                    '-o', str(path/'native')], check=True)
    subprocess.run([str(path/'native')], check=True)
print('native dialog interception: one borrowed launch, destruction before rejection, arbitrary names; four scalar result projections')
