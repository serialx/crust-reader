"""Production catalog callbacks, linked to the real Rust state machine.

CATALOG_SOURCE_REVISION replays the C++ callbacks from a Git revision so the
regressions can also be demonstrated against the pre-fix firmware.
"""
import os
import pathlib
import signal
import subprocess
import sys
import tempfile
import unittest

from test_adapter import method

ROOT = pathlib.Path(__file__).resolve().parents[2]
LIBRARY = pathlib.Path(sys.argv.pop(1)) if len(sys.argv) > 1 and sys.argv[1].endswith('.a') else next(
    (ROOT / 'build/test/xp-ffi-host-target').glob('*/release/libxp_ffi.a'))


def source(path):
    revision = os.environ.get('CATALOG_SOURCE_REVISION')
    if revision:
        return subprocess.check_output(['git', 'show', f'{revision}:{path}'], cwd=ROOT, text=True)
    return (ROOT / path).read_text()


def server_oracle():
    # Keep the old constructor, cancellation and panel-order witnesses against
    # the same Rust selection logic. app_owner and app_bridge test the new host.
    if os.environ.get('CATALOG_SOURCE_REVISION'):
        return source('src/activities/settings/OpdsServerListActivity.cpp')
    return source('test/ui_catalog/native_servers.inc')


class Review(unittest.TestCase):
    def compile_run(self, code, *, browser_oom=False):
        with tempfile.TemporaryDirectory() as directory:
            path = pathlib.Path(directory) / 'fixture.cpp'
            path.write_text(code)
            binary = path.with_suffix('')
            subprocess.run(['c++', '-std=c++20', '-DXP_SD_FONT_CATALOG', '-pthread', '-fsanitize=address,undefined',
                            '-fno-omit-frame-pointer', '-I' + str(ROOT / 'rust/crates/xp-ffi/include'),
                            '-I' + str(ROOT / 'freeink-sdk/libs/ui/FreeInkUI/include'),
                            '-I' + str(ROOT / 'test/ui_catalog'), '-I' + str(ROOT / 'src/activities'),
                            str(path), str(ROOT / 'test/cmake/xp_ffi_host.cpp'), str(LIBRARY),
                            '-o', str(binary)], check=True)
            subprocess.run([str(binary)], check=True, timeout=10)
            if browser_oom:
                failed = subprocess.run([str(binary), 'browser-oom'], timeout=10)
                self.assertEqual(failed.returncode, -signal.SIGABRT)

    def test_catalog_presentation(self):
        self.compile_run((ROOT / 'test/ui_catalog/presentation.inc').read_text())

    def test_network_children_and_transfers(self):
        catalog = source('src/activities/CatalogActivity.cpp')
        browser = source('src/activities/browser/OpdsBookBrowserActivity.cpp')
        names = ['onExit', 'checkAndConnectWifi', 'transition', 'launchWifiSelection',
                 'wifiSelectionCancelled', 'launchSearch', 'catalogEffect', 'beginDownload',
                 'onDownloadProgress', 'downloadFile', 'finishDownload']
        callbacks = [method(catalog, '::' + name + '(') for name in names]
        callbacks.extend(method(browser, '::' + name + '(') for name in ['downloadFinished', 'startBrowse'])
        hub = source('src/activities/settings/PluginHubInstallActivity.cpp')
        callbacks.append(method(hub, '::wifiSelectionCancelled('))
        fixture = (ROOT / 'test/ui_catalog/network_fixture.inc').read_text()
        self.compile_run(fixture.replace('// NETWORK_METHODS', '\n'.join(callbacks)))

    def test_popup_open_orders_publication_without_waiting_for_panel(self):
        ui = source('src/activities/CatalogUiActivity.cpp')
        plugin = source('src/activities/plugins/PluginCatalogActivity.cpp')
        render = '\n'.join(method(ui, '::' + name + '(') for name in
                           ['render', 'updateRust', 'publishCatalogScene', 'closeRouting'])
        activate = method(plugin, '::activateIndex(')
        # Keep the production picker/Hub dispatch; unrelated plugin loading is
        # outside this fixture's service boundary.
        activate = activate[:activate.index('    const int syntheticHubRows')] + '  }\n}'
        build = method(ui, '::buildCatalogScene(')
        snapshot = build[build.index('  {\n    ModelLock lock'):build.index('  prepareRows();')]
        fixture = (ROOT / 'test/ui_catalog/publication_fixture.inc').read_text()
        self.compile_run(fixture.replace('// RENDER_METHODS', render)
                         .replace('// ACTIVATE_METHOD', activate)
                         .replace('// SNAPSHOT_CODE', snapshot))

    def test_server_selection_and_editor_return(self):
        server = server_oracle()
        fixture = (ROOT / 'test/ui_catalog/server_selection.inc').read_text()
        names = ['onEnter', 'activateIndex', 'handleSelection']
        if '::reloadServers(' in server:
            names.append('reloadServers')
        methods = '\n'.join(method(server, '::' + name + '(') for name in names)
        self.compile_run(fixture.replace('// SERVER_METHODS', methods), browser_oom=True)

    def test_server_reload_cannot_publish_old_row_hits(self):
        ui = source('src/activities/CatalogUiActivity.cpp')
        server = server_oracle()
        fixture = (ROOT / 'test/ui_catalog/publication_fixture.inc').read_text().split('struct PluginCatalogActivity:')[0]
        build = method(ui, '::buildCatalogScene(')
        snapshot = build[build.index('  {\n    ModelLock lock'):build.index('  prepareRows();')]
        fixture = fixture.replace('// SNAPSHOT_CODE', snapshot).replace('// RENDER_METHODS', '\n'.join(
            method(ui, '::' + name + '(') for name in ['render', 'updateRust', 'publishCatalogScene', 'closeRouting']))
        reload_method = method(server, '::reloadServers(') if '::reloadServers(' in server else ''
        callback = method(server, '::handleSelection(').split('  auto resultHandler = ')[1].split('\n  };', 1)[0] + '\n  };'
        fixture += r'''
#include <utility>
struct ActivityResult {};
struct {void loadFromFile(){}} OPDS_STORE;
struct OpdsServerListActivity:CatalogUiActivity {
 struct {bool processOver(Renderer&,int,OpdsServerListActivity*){return false;}} optionPopup;
 int mappedInput=0;
 void render(RenderLock&&);void resetSelection(){}
 void reloadServers(XpUiCatalogSelection);
 void reload(){auto resultHandler = ''' + callback + r''' resultHandler(ActivityResult{});}
};
''' + reload_method + '\n' + method(server, '::render(') + r'''
int main(){
 OpdsServerListActivity a;xp_ui_catalog_init(&a.ui,XP_UI_CATALOG_SERVERS,-1,0);std::promise<void> painted,refreshed,started;
 a.renderer.painted=painted.get_future().share();a.renderer.refreshed=refreshed.get_future().share();
 auto drawing=std::async(std::launch::async,[&]{a.render(RenderLock{});});
 a.renderer.painting.get_future().wait();
 auto reload=std::async(std::launch::async,[&]{started.set_value();a.reload();});
 started.get_future().wait();
 const bool ordered=reload.wait_for(std::chrono::milliseconds(30))==std::future_status::timeout;
 painted.set_value();a.renderer.panel.get_future().wait();
 const bool independent=reload.wait_for(std::chrono::milliseconds(100))==std::future_status::ready;
 if(!independent){refreshed.set_value();drawing.get();reload.get();assert(independent);}
 reload.get();bool ready;{ModelLock lock(a);ready=a.publication.ready;}
 refreshed.set_value();drawing.get();assert(!ready && ordered);
}
'''
        self.compile_run(fixture)

    def test_sdk_long_press_routes_only_published_rows(self):
        cpp = source('src/activities/CatalogUiActivity.cpp')
        callbacks = '\n'.join(method(cpp, '::' + name + '(') for name in
                              ['updateRust', 'applyRustEffect', 'publishCatalogScene'])
        self.compile_run(r"""
#include <cassert>
#include <initializer_list>
#include "xp_ui_catalog.h"
#define LOG_DBG(...) ((void)0)
namespace haptic_feedback {
int taps=0,holds=0;
void touchAction(bool held){++(held?holds:taps);}
}
struct MappedInputManager {
 enum class Button {Confirm};int probes=0;
 void wasLongPressed(Button,unsigned ms){assert(ms==1000);++probes;}
};
struct ModelLock {template<class T>explicit ModelLock(T&) {}};
struct CatalogUiActivity {
 void requestUpdate(){assert(false);}
 XpUiSceneGate gate{};XpUiSceneGate& sceneGate(){return gate;}
 struct {bool ready=true;} publication;
 XpUiCatalogState ui{},paintState{};XpUiCatalogHits publishedHits{},nextHits{};XpUiListState next{};
 MappedInputManager mappedInput;
 void publishCatalogScene(bool);
 int listCount(){return 8;}bool hasSearch(){return true;}uint8_t pageLinks(){return 0;}
 XpUiEffect updateRust(const XpUiInput&);void applyRustEffect(const XpUiEffect&);
 void onBackButton(){assert(false);}void activateIndex(int){assert(false);}
 int actions=0;
 void catalogEffect(const XpUiEffect& e){
  if(!e.kind)return;
  assert(e.kind==XP_UI_CATALOG_UNINSTALL && e.value==4);
  ++actions;
  assert(haptic_feedback::holds+mappedInput.probes==actions);
 }
};
""" + callbacks + r"""
int main(){
 CatalogUiActivity a;xp_ui_catalog_init(&a.ui,XP_UI_CATALOG_PLUGINS,-1,0);
 a.ui.mode=XP_UI_CATALOG_PLUGIN_PICKER;
 auto& h=a.nextHits;h.rows=1;h.row_area={0,0,100,100};h.heights[0]=100;h.first_index=4;
 h.controls[0]={{200,0,100,100},XP_UI_CATALOG_SEARCH,0,1,0};h.control_count=1;
 a.paintState=a.ui;a.publishCatalogScene(true);
 auto hold=[&](int x){XpUiInput input{};input.touch_x=x;
  input.reserved=XP_UI_CATALOG_LONG_TOUCH;a.applyRustEffect(a.updateRust(input));};
 hold(20);assert(a.actions==1 && haptic_feedback::holds==1);
 for(int x:{-1,200})hold(x);
 a.ui.popup=1;hold(20);assert(a.ui.popup);
 a.ui.popup=0;a.publication.ready=false;hold(20);
 a.paintState=a.ui;a.publishCatalogScene(true);assert(a.publication.ready);hold(20);assert(a.actions==2);
 a.ui.popup=1;XpUiInput input{};input.touch_flags=XP_UI_TOUCH_RELEASED;input.touch_x=500;
 a.applyRustEffect(a.updateRust(input));assert(!a.ui.popup && haptic_feedback::taps==1);
 input={};input.held=XP_UI_CONFIRM;input.held_ms=1000;
 a.applyRustEffect(a.updateRust(input));a.applyRustEffect(a.updateRust(input));
 input={};input.released=XP_UI_CONFIRM;a.applyRustEffect(a.updateRust(input));
 assert(a.actions==3 && a.mappedInput.probes==1 && haptic_feedback::holds==2);
 xp_ui_scene_gate_reject(&a.gate);hold(20);assert(a.actions==3 && haptic_feedback::holds==2);
}
""")

    def test_sdk_contacts_retain_original_owner(self):
        sdk = (ROOT / 'freeink-sdk/libs/hardware/InputManager/src/InputManager.cpp').read_text()
        mapped = source('src/MappedInputManager.cpp')
        ui = source('src/activities/CatalogUiActivity.cpp')
        snapshot = method(source('src/components/UiAppHelpers.h'), 'inline freeink::ui::InputSnapshot touchSnapshotFrom(')
        sdk_methods = '\n'.join(method(sdk, '::' + name + '(') for name in
                                ['serviceTouch', 'wasTouchTap', 'wasTouchLongPress', 'suppressTouchContact',
                                 'isTouchTapCandidate', 'isTouchHeldAt', 'wasTouchReleased'])
        mapped_methods = '\n'.join(method(mapped, '::' + name + '(') for name in
                                   ['wasScreenTapped', 'wasScreenLongPress', 'wasScreenTouchDown',
                                    'isScreenTouchHeld', 'wasScreenTouchReleased'])
        callbacks = '\n'.join(method(ui, '::' + name + '(') for name in ['loop', 'updateRust'])
        fixture = (ROOT / 'test/ui_catalog/touch_fixture.inc').read_text()
        self.compile_run(fixture.replace('// SDK_METHODS', sdk_methods)
                         .replace('// MAPPED_METHODS', mapped_methods)
                         .replace('// SNAPSHOT_METHOD', snapshot)
                         .replace('// CATALOG_METHODS', callbacks))

    def test_unauthorized_back_follows_production_callback(self):
        plugin = source('src/activities/plugins/PluginCatalogActivity.cpp')
        methods = '\n'.join(method(plugin, '::' + name + '(') for name in
                            ['fetchBrowseResponse', 'performSearch', 'onBackButton', 'exitCatalog'])
        self.compile_run(r'''
#include <cassert>
#include <string>
#include <vector>
#include <memory>
#include "xp_ui_catalog.h"
namespace plugincatalog {constexpr size_t MAX_REQUEST_BYTES=16384;}
constexpr int REQUEST_REFUSED=-2;
constexpr auto BROWSE_TMP_PATH="browse";
constexpr unsigned MAX_BROWSE_RESPONSE=1;
namespace pluginhttp {
struct RequestSpec {std::string url,method,body; std::vector<int> headers;};
int status=200,requests=0;
int requestToFile(void*,const std::string&,const std::string&,const std::string&,
                  const std::vector<int>&,const char*,unsigned){++requests;return status;}
}
struct {void remove(const char*){}} Storage;
struct StrId {enum {STR_PLUGIN_MANIFEST_INVALID,STR_FETCH_FEED_FAILED};};
struct PluginCatalogActivity;
struct ResourceLock {explicit ResourceLock(PluginCatalogActivity&) {}};
struct ModelLock {explicit ModelLock(PluginCatalogActivity&) {}};
struct PluginCatalogActivity {
 enum class State {CHECK_WIFI,WIFI_SELECTION,SEARCH_INPUT,LOADING,BROWSING,DOWNLOADING,
                  ERROR,PLUGIN_PICKER,LIST_PICKER,DONE,NO_TOKEN,AUTH};
 XpUiCatalogState ui{};
 struct Manifest {
  bool xml=false; std::string xmlItem="item";
  pluginhttp::RequestSpec browseReq{};std::vector<int> browseLists;
  bool isXmlList(){return xml;}
 } manifest;
 std::unique_ptr<int> session;
 bool rootMode=false,searchActive=false;int starts=0,checks=0,exits=0;
 std::string searchQuery,browseCurrentUrl;std::vector<std::string> browseHistory;
 PluginCatalogActivity(){xp_ui_catalog_init(&ui,XP_UI_CATALOG_PLUGINS,-1,0);}
 State getState(){return static_cast<State>(ui.mode);}
 void setState(State s){xp_ui_catalog_mode(&ui,static_cast<uint8_t>(s));}
 void requestUpdate(){}
 bool authorizeRequest(int& status,bool initial=false){
  assert(initial==(checks%2==0));
  assert(status==(initial?0:pluginhttp::status));
  ++checks;
  return initial; // The fixture has a token and no password grant.
 }
 void fail(int){assert(false);}
 bool substituted(const std::string& s,std::string& out,const void*,size_t){out=s;return true;}
 bool buildRequest(pluginhttp::RequestSpec&,const std::string&,const std::string&,const std::vector<int>&,void*,std::string_view){return true;}
 std::string_view activeBrowseOrigin(){return {};}
 std::string activeBrowseUrl(){return "search";}std::string activeBrowseBody(){return {};}
 void releaseRows(){}void resetSelection(){}
 void beginLoading(){setState(State::LOADING);}
 void fetchPage(int){fetchBrowseResponse();}
 void startBrowse(){++starts;fetchPage(1);}
 void enterPluginPicker(){++exits;setState(State::PLUGIN_PICKER);}
 void onGoHome(){assert(false);}void finish(){assert(false);}
 bool fetchBrowseResponse();void performSearch(const std::string&);void onBackButton();void exitCatalog();
 void back(){XpUiSceneGate gate{};XpUiInput i{};i.released=XP_UI_BACK;
  auto e=xp_ui_catalog_update(&ui,&gate,nullptr,&i,{2,1,0});if(e.kind==XP_UI_CANCEL)onBackButton();}
};
''' + methods + r'''
int main(){
 for(int status:{401,403})for(bool xml:{false,true}){
  PluginCatalogActivity a;pluginhttp::status=status;a.manifest.xml=xml;
  if(xml){a.browseHistory={"root"};a.browseCurrentUrl="child";a.fetchBrowseResponse();}
  else a.performSearch("query");
  assert(a.getState()==PluginCatalogActivity::State::NO_TOKEN);
  const int requests=pluginhttp::requests;a.back();
  assert(a.getState()==PluginCatalogActivity::State::PLUGIN_PICKER);
  assert(a.exits==1 && a.starts==0 && a.checks==2 && pluginhttp::requests==requests);
 }
 PluginCatalogActivity auth;auth.setState(PluginCatalogActivity::State::AUTH);auth.back();
 assert(auth.getState()==PluginCatalogActivity::State::NO_TOKEN && auth.exits==0);
 PluginCatalogActivity search;pluginhttp::status=200;search.performSearch("query");
 search.setState(PluginCatalogActivity::State::BROWSING);search.back();
 assert(!search.searchActive && search.searchQuery.empty() && search.starts==1 && search.exits==0);
}
''')


if __name__ == '__main__':
    unittest.main()
