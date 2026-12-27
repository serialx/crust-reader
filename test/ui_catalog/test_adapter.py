"""Exercise frozen native arena failure paths with a busy panel."""
import pathlib
import subprocess
import tempfile
import unittest
ROOT = pathlib.Path(__file__).resolve().parents[2]

def method(source, name):
    start = source.index(name)
    start = source.rfind('\n', 0, start) + 1
    brace = source.index('{', start)
    depth = 1
    end = brace + 1
    while depth:
        depth += (source[end] == '{') - (source[end] == '}')
        end += 1
    return source[start:end]

class Adapter(unittest.TestCase):
    def test_growth_failure_can_retry_without_overlap(self):
        source = (ROOT/'test/plugin_catalog/native/activities/CatalogUiActivity.cpp').read_text()
        reserve = method(source, '::reserveCommands(')
        build = method(source, '::buildCatalogScene(')
        # The entry guards are the production retry path; later layout is mocked.
        build = build[:build.index('  {\n    ModelLock lock')] + '  return true;\n}'
        fixture = r"""
#include <cassert>
#include <algorithm>
#include <memory>
#include <cstdint>
#define LOG_ERR(...) ((void)0)
unsigned failAt=0,live=0,peak=0;
struct XpUiCommand { char bytes[32]; XpUiCommand(){peak=std::max(peak,++live);} ~XpUiCommand(){--live;} };
struct XpUiScene {};
template<class T> std::unique_ptr<T> makeUniqueNoThrow(unsigned n) {
 if(n==failAt)return {};
 return std::unique_ptr<T>(new typename std::remove_extent<T>::type[n]);
}
struct CatalogUiActivity {
 std::unique_ptr<XpUiCommand[]> commands;uint16_t capacity=0;
 int listCount(){return 14;}
 void prepareRows() {}
 bool reserveCommands(uint16_t);
 bool buildCatalogScene(XpUiScene&);
};
""" + reserve + build + r"""
int main(){
 CatalogUiActivity a; XpUiScene scene;
 failAt=48;assert(!a.reserveCommands(48));assert(!a.commands);assert(live==0);
 failAt=0;assert(a.reserveCommands(48));assert(live==48);
 failAt=64;assert(!a.reserveCommands(64));assert(live==0);
 failAt=0;assert(a.buildCatalogScene(scene));assert(live==64);assert(peak==64);
 assert(a.reserveCommands(128));assert(!a.reserveCommands(144));assert(live==128);
}
"""
        self.compile_run(fixture)

    def test_resource_lifetime_and_panel_independence(self):
        source = (ROOT/'test/plugin_catalog/native/activities/CatalogUiActivity.cpp').read_text()
        render = method(source, '::render(')
        fixture = r"""
#include <cassert>
#include <chrono>
#include <future>
#include <mutex>
#include <string>
#include <vector>
#define LOG_ERR(...) ((void)0)
#include "xp_ui_catalog.h"
XpUiCatalogResult xp_ui_catalog_view(uint8_t step,XpUiCatalogWork work) {
 assert(step==XP_CATALOG_PAINT && !work.paint->bands);
 return XP_CATALOG_BUFFER;
}
struct RenderLock {};
struct HalDisplay {enum {FAST_REFRESH};};
struct Margin {short top=0,bottom=0;};
Margin catalogContentMargin(){return {};}
struct {unsigned visit() const {return 1;}} activityManager;
struct CatalogUiActivity;
struct ResourceLock {std::unique_lock<std::recursive_mutex> lock;ResourceLock(CatalogUiActivity&);};
struct ModelLock {explicit ModelLock(CatalogUiActivity&) {}};
struct Renderer {
 std::promise<void> painting,panel;
 std::shared_future<void> painted,refreshed;
 const char* text=nullptr;
 bool drawUiScene(XpUiScene&,const int*) {
  painting.set_value(); painted.wait(); assert(std::string(text)==std::string(4096,'a')); return true;
 }
 int getScreenWidth()const{return 600;}
 int getScreenHeight()const{return 800;}
 void displayWindow(int,int,int,int){displayBuffer(0);}
 void displayBuffer(int) {panel.set_value();refreshed.wait();}
};
struct CatalogUiActivity {
 XpUiCatalogState paintState{};
 unsigned downloadVisit=0;
 bool drawProgressWindow(XpUiScene& scene,const int& paint,XpUiRect){return renderer.drawUiScene(scene,&paint);}
 std::recursive_mutex resources;
 Renderer renderer;
 std::vector<std::string> rows{std::string(4096,'a')};
 struct {bool ready=false;} publication;
 bool sceneFailed=false;
 std::string name="catalog";
 bool buildRustScene(XpUiScene&) {renderer.text=rows[0].c_str();return true;}
 int rustResources() {return 0;}
 void publishCatalogScene(bool painted){sceneFailed=!painted;publication.ready=painted;}
 void render(RenderLock&&);
};
ResourceLock::ResourceLock(CatalogUiActivity& a):lock(a.resources) {}
""" + render + r"""
int main(){
 for(int mutation=0;mutation<3;++mutation){
  CatalogUiActivity a;std::promise<void> painted,refreshed;
  a.renderer.painted=painted.get_future().share();a.renderer.refreshed=refreshed.get_future().share();
  auto drawing=std::async(std::launch::async,[&]{a.render(RenderLock{});});
  a.renderer.painting.get_future().wait();
  auto change=std::async(std::launch::async,[&]{ResourceLock lock(a);
   if(mutation==0)a.rows={std::string(8192,'b')};
   else if(mutation==1)std::vector<std::string>().swap(a.rows);
   else {auto selected=std::move(a.rows[0]);std::vector<std::string>().swap(a.rows);assert(selected.size()==4096);}
  });
  assert(change.wait_for(std::chrono::milliseconds(30))==std::future_status::timeout);
  painted.set_value();a.renderer.panel.get_future().wait();
  const bool independent=change.wait_for(std::chrono::milliseconds(100))==std::future_status::ready;
  refreshed.set_value();change.get();drawing.get();assert(independent);
 }
}
"""
        self.compile_run(fixture, sanitize=True)


    def test_auth_poll_does_not_wait_for_panel(self):
        source = method((ROOT/'test/plugin_catalog/native/PluginCatalogActivity.cpp').read_text(), '::pollAuth(')
        # ESP32 long is 32-bit; the host's long is 64-bit.
        source = source[:source.index('  pluginhttp::Value doc;')].replace('static_cast<long>', 'static_cast<int32_t>') + '}\n'
        fixture = r"""
#include <cassert>
#include <chrono>
#include <future>
#include <mutex>
#include <string>
std::mutex panel,model;
using String=std::string;
struct StrId {enum {STR_PLUGIN_AUTH_FAILED,STR_FETCH_FEED_FAILED};};
unsigned millis(){return 10;}
struct Request {std::string url,body,method; int headers;};
namespace pluginhttp { using RequestSpec = Request; }
void substituteAll(std::string&,const char*,const std::string&){}
struct PluginCatalogActivity;
struct RenderLock {std::unique_lock<std::mutex> lock;RenderLock(PluginCatalogActivity&):lock(panel){}};
struct ModelLock {std::unique_lock<std::mutex> lock;ModelLock(PluginCatalogActivity&):lock(model){}};
struct PluginCatalogActivity {
 unsigned authDeadlineMs=1000,authIntervalMs=500;
 struct {unsigned auth_next_poll_ms=0;} ui;
 struct {Request pollReq;} manifest;
 std::string authDeviceCode;
 bool requested=false, fits=true;int error=-1;
 void fail(int id){error=id;}
 bool buildRequest(Request&, const std::string&,const std::string&,int,void*,std::string_view,bool){return fits;}
 int apiRequest(Request,String&){requested=true;return -1;}
 void pollAuth();
};
""" + source + r"""
int main(){PluginCatalogActivity a;std::unique_lock<std::mutex> busy(panel);
 auto run=std::async(std::launch::async,[&]{a.pollAuth();});
 bool polled=run.wait_for(std::chrono::milliseconds(100))==std::future_status::ready;
 busy.unlock();run.get();assert(polled && a.requested && a.ui.auth_next_poll_ms==510);
 a.requested=false;a.fits=false;a.pollAuth();assert(!a.requested && a.error==StrId::STR_FETCH_FEED_FAILED);
}
"""
        self.compile_run(fixture)

    def test_screen_loan_during_network_dispatch(self):
        # The device shell is excluded from app-test. Compile its two decisions
        # without a screen accessor. Only the caller holds the screen loan.
        catalog = ROOT / 'rust/crates/xp-ffi/src/app/catalog'
        shell = (catalog / 'shell.rs').read_text()
        network = (ROOT / 'rust/crates/xp-ui/src/catalog/network.rs').read_text()
        network = network[network.rindex('#[', 0, network.index('pub enum Command')):]
        methods = '\n'.join(method(shell, 'fn ' + name + '(')
                            for name in ('check_wifi', 'finish_download'))
        wifi = method(shell, 'driver::Action::Retry => {').split('{', 1)[1][:-1]
        cases = []
        for file in ('opds.rs', 'hub.rs', 'plugins/binding/screen.rs'):
            src = (catalog / file).read_text()
            cases.append(method(src, 'if shell.check_wifi(false)'))
        for file in ('opds/acquire.rs', 'hub.rs', 'plugins/binding/screen.rs'):
            src = (catalog / file).read_text()
            for _ in range(2 if file == 'opds/acquire.rs' else 1):
                finish = method(src, 'if let Some(cancelled) = shell.finish_download(')
                cases.append(finish)
                src = src[src.index(finish) + len(finish):]

        fixture = r"""
#![allow(dead_code, unused_unsafe)]
use std::cell::Cell;
mod network {
    use super::*;
    // NETWORK
}
use network::{Command, Event};
const WIFI_SELECTION:u8=1;
const SEARCH_INPUT:u8=2;
const DOWNLOADING:u8=5;
const BROWSING:u8=4;
struct State;
impl State {
    fn set_mode(&mut self,_:u8) {unreachable!()}
    fn progress(&mut self,_:u32,_:u32,_:u32)->bool {unreachable!()}
}
type Download=u32;
const STR_FETCH_FEED_FAILED:u16=6;
const STR_DOWNLOAD_FAILED:u16=7;
fn format_failed(_: &mut [u8], _:u32)->usize {0}
mod physical {pub const WIFI_CONNECTED:u8=0; pub const WIFI_ADDRESS:u8=1;}
thread_local! {static WIFI:Cell<u8> = const {Cell::new(0)};}
struct Radio {wifi:fn(u8)->u8}
static PHYSICAL:Radio=Radio{wifi:|q|{println!("wifi {q}"); (WIFI.get()>q) as u8}};
struct Shell {home_after_cancel:Cell<bool>}
impl Shell {
    fn launch_wifi(&self){println!("picker")}
    fn go_home(&self){println!("home")}
    fn fail(&self,id:u16,detail:&[u8]){println!("fail {id} {detail:?}")}
    fn log_error(&self,_:&[u8]){}
    // DECISIONS
}
struct Screen;
impl Screen {
    fn browse(&mut self,_:&Shell){println!("browse")}
    fn retry(&mut self,_:&Shell){println!("retry")}
    fn download_finished(&mut self,_:&Shell,cancelled:bool){println!("done {cancelled}")}
    fn dispatch(&mut self, shell:&Shell, case:u8, result:u32){
        let code=result;
        let detail=[42];
        match case {
            // CALLS
            _=>unreachable!()
        }
    }
}
// The outer retry action can take a fresh loan after the radio check.
struct Loop(Shell);
impl std::ops::Deref for Loop {
    type Target=Shell;
    fn deref(&self)->&Shell {&self.0}
}
impl Loop {
    fn screen(&self)->Screen {println!("take"); Screen}
    fn retry(&self){ // RETRY
    }
}
fn main(){
    let owner=Loop(Shell{home_after_cancel:Cell::new(false)});
    for wifi in 0..3 {
        WIFI.set(wifi);
        for case in 0..3 { Screen.dispatch(&owner, case, 0); }
        owner.retry();
    }
    for case in 3..7 {
        for result in [0,1,5,3] { Screen.dispatch(&owner,case,result); }
        owner.home_after_cancel.set(true);
        Screen.dispatch(&owner,case,3);
        owner.home_after_cancel.set(false);
    }
}
"""
        calls = '\n'.join(f'{i} => {{ {code} }}' for i, code in enumerate(cases))
        fixture = (fixture.replace('// NETWORK', network).replace('// RETRY', wifi)
                   .replace('// DECISIONS', methods.replace('pub(in crate::app) ', ''))
                   .replace('// CALLS', calls))
        with tempfile.TemporaryDirectory() as directory:
            path = pathlib.Path(directory) / 'loan.rs'
            path.write_text(fixture)
            binary = path.with_suffix('')
            subprocess.run(['rustc', '--edition=2021', str(path), '-o', str(binary)],
                           cwd=ROOT / 'rust', check=True)
            events = subprocess.check_output([str(binary)], timeout=5, text=True).splitlines()
        up = ['wifi 0', 'wifi 1']
        expected = (['wifi 0', 'picker'] * 4 + (up + ['picker']) * 4
                    + (up + ['browse']) * 3 + up + ['take', 'retry'])
        for detail in ('[]', '[]', '[]', '[42]'):
            expected.extend(['done false', f'fail 7 {detail}', f'fail 6 {detail}', 'done true', 'home'])
        self.assertEqual(events, expected)

    def compile_run(self, source, sanitize=False):
        with tempfile.TemporaryDirectory() as directory:
            path = pathlib.Path(directory)/'fixture.cpp';path.write_text(source)
            binary = path.with_suffix('')
            subprocess.run(['c++'] + (['-fsanitize=address,undefined','-fno-omit-frame-pointer'] if sanitize else []) + ['-std=c++20','-pthread','-include','initializer_list','-I'+str(ROOT/'rust/crates/xp-ffi/include'),str(path),'-o',str(binary)],check=True)
            subprocess.run([str(binary)],check=True,timeout=5)

if __name__ == '__main__': unittest.main()
