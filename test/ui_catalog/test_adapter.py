"""Exercise production transfer-pump and arena failure paths with a busy panel."""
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
    def test_download_releases_font_cache_under_render_lock_only(self):
        path = ROOT/'src/activities/CatalogActivity.cpp'
        source = method(path.read_text(), '::downloadFile(')
        fixture = r"""
#include <cassert>
#include <string>
#include <vector>
#define LOG_ERR(...) ((void)0)
bool rendering = false;
int releases = 0;
struct RenderLock {
  RenderLock() { assert(!rendering); rendering = true; }
  ~RenderLock() { rendering = false; }
};
struct FontCache {
  void releaseSdFontCaches() { assert(rendering); ++releases; }
};
struct Renderer {
  FontCache cache;
  FontCache* getFontCacheManager() { return &cache; }
};
struct {
  unsigned getFreeHeap() { assert(!rendering); return 100; }
  unsigned getMaxAllocHeap() { return 100; }
} ESP;
struct HttpDownloader {
  enum DownloadError { OK, HTTP_ERROR, UNAUTHORIZED };
  static int lastStatus() { return 200; }
  struct Header {};
  static constexpr unsigned MIN_TLS_FREE_HEAP = 20, MIN_TLS_MAX_ALLOC = 10;
  template<class... Args> static DownloadError postToFile(Args&&...) { assert(!rendering); return OK; }
  template<class... Args> static DownloadError downloadToFile(Args&&...) { assert(!rendering); return OK; }
};
struct ModelLock { template<class T> ModelLock(T&) { assert(!rendering); } };
constexpr int XP_UI_CATALOG_DOWNLOADING = 0;
void xp_ui_catalog_mode(int*, int) {}
struct CatalogActivity {
  Renderer renderer;
  int ui = 0;
  int lastDownloadStatus = 0;
  size_t downloadProgress = 0, downloadTotal = 0;
  bool cancelDownload = false;
  void onDownloadProgress(size_t, size_t) {}
  HttpDownloader::DownloadError downloadFile(const std::string&, const std::string&, const std::string&,
                                            const std::string&, const std::vector<HttpDownloader::Header>&,
                                            const std::string*, const char*, std::string* = nullptr);
};
""" + source + r"""
int main() {
  CatalogActivity activity;
  const std::string body = "request";
  assert(activity.downloadFile("url", "dest", "", "", {}, nullptr, nullptr) == HttpDownloader::OK);
  assert(activity.downloadFile("url", "dest", "", "", {}, &body, nullptr) == HttpDownloader::OK);
  assert(releases == 2);
}
"""
        self.compile_run(fixture)

    def test_progress_polls_before_panel_finishes(self):
        path = ROOT/'src/activities/CatalogActivity.cpp'
        source = method(path.read_text(), '::onDownloadProgress(')
        fixture = r"""
#include <cassert>
#include <algorithm>
#include <chrono>
#include <future>
#include <mutex>
#include <cstddef>
using std::size_t;
std::mutex panel,model;
struct MappedInputManager {
 enum class Button { Back };
 int event=0, polls=0;
 void update(bool) { ++polls; }
 bool wasReleased(Button) {return event==1;}
 bool wasHomeGesture() {return event==2;}
};
struct Touch {bool touchReleased;};
Touch touchSnapshotFrom(MappedInputManager& i){return {i.event==3};}
unsigned millis(){return 10;}
struct State{};
bool xp_ui_catalog_progress(State*,size_t,size_t,unsigned){return false;}
struct CatalogActivity;
struct RenderLock {std::unique_lock<std::mutex> lock; RenderLock(CatalogActivity&):lock(panel){}};
struct ModelLock {std::unique_lock<std::mutex> lock; ModelLock(CatalogActivity&):lock(model){}};
struct RustActivityAdapter { bool cancelDownload=false; void loop(){cancelDownload=true;} };
struct CatalogActivity:RustActivityAdapter {
 State ui; MappedInputManager mappedInput; size_t downloadProgress=0,downloadTotal=0;
 bool goHomeAfterCancel=false;
 void requestUpdate(bool) {}
 void onDownloadProgress(size_t,size_t);
};
""" + source + r"""
int main(){
 for(int event=1;event<=3;event++) {
  CatalogActivity activity; activity.mappedInput.event=event;
  std::unique_lock<std::mutex> busy(panel);
  auto run=std::async(std::launch::async,[&]{activity.onDownloadProgress(123,456);});
  bool polled=run.wait_for(std::chrono::milliseconds(100))==std::future_status::ready;
  busy.unlock();run.get();
  assert(polled);assert(activity.mappedInput.polls==1);assert(activity.cancelDownload);
  assert(activity.goHomeAfterCancel==(event==2));
 }
}
"""
        self.compile_run(fixture)

    def test_opds_download_return(self):
        catalog = (ROOT/'src/activities/CatalogActivity.cpp').read_text()
        browser = (ROOT/'src/activities/browser/OpdsBookBrowserActivity.cpp').read_text()
        source = '\n'.join([method(catalog, '::finishDownload('),
                            method(browser, '::downloadFinished('),
                            method(browser, '::startBrowse(')])
        fixture = r"""
#include <cassert>
#include <string>
#define LOG_ERR(...) ((void)0)
enum class StrId { STR_FETCH_FEED_FAILED, STR_DOWNLOAD_FAILED };
struct HttpDownloader {
  enum DownloadError { OK, ABORTED, HTTP_ERROR, FILE_ERROR, REQUEST_TOO_LARGE };
};
struct CatalogActivity {
  bool goHomeAfterCancel = false;
  std::string trace;
  void onGoHome() { trace += "home"; }
  void fail(StrId id, const std::string& detail) {
    assert(id == StrId::STR_DOWNLOAD_FAILED && detail.empty());
    trace += "error";
  }
  virtual void downloadFinished(bool) = 0;
  void finishDownload(HttpDownloader::DownloadError, const std::string& = {});
};
struct OpdsBookBrowserActivity : CatalogActivity {
  std::string currentPath = "/search?q=stars&page=2";
  void releaseEntries() { trace += "release "; }
  void resetSelection() { trace += "reset "; }
  void beginLoading() { trace += "loading "; }
  void fetchFeed(const std::string& path) { trace += path; }
  void startBrowse();
  void downloadFinished(bool) override;
};
""" + source + r"""
int main() {
  for (auto result : {HttpDownloader::OK, HttpDownloader::ABORTED}) {
    OpdsBookBrowserActivity browser;
    browser.finishDownload(result);
    assert(browser.trace == "release reset loading /search?q=stars&page=2");
  }
  OpdsBookBrowserActivity home;
  home.goHomeAfterCancel = true;
  home.finishDownload(HttpDownloader::ABORTED);
  assert(home.trace == "home");
  for (auto result : {HttpDownloader::HTTP_ERROR, HttpDownloader::FILE_ERROR}) {
    OpdsBookBrowserActivity browser;
    browser.finishDownload(result);
    assert(browser.trace == "error");
  }
}
"""
        self.compile_run(fixture)

    def test_growth_failure_can_retry_without_overlap(self):
        source = (ROOT/'src/activities/CatalogUiActivity.cpp').read_text()
        reserve = method(source, '::reserveCommands(')
        build = method(source, '::buildCatalogScene(')
        # The entry guards are the production retry path; later layout is mocked.
        build = build[:build.index('  XpUiCatalogState snapshot')] + '  return true;\n}'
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

    def test_original_width_page_metadata_bridge(self):
        source = (ROOT/'src/activities/browser/OpdsBookBrowserActivity.h').read_text()
        declaration = method(source, 'pageNumbers(').replace(' const override', ' const')
        fixture = '#include <cassert>\n#include "xp_ui_catalog.h"\nstruct Browser { int pageCurrent,pageTotal;\n' + declaration + r"""
};
int main(){
 for(int current: {0,1,32767,32768,65535,65536,2147483647})
 for(int total: {0,1,32767,32768,65535,65536,2147483647}) {
  Browser browser{current,total};XpUiCatalogLayout layout{};
  browser.pageNumbers(layout.page_current,layout.page_total);
  assert(layout.page_current==current && layout.page_total==total);
 }
}
"""
        self.compile_run(fixture)

    def test_resource_lifetime_and_panel_independence(self):
        source = (ROOT/'src/activities/CatalogUiActivity.cpp').read_text()
        render = method(source, '::render(')
        fixture = r"""
#include <cassert>
#include <chrono>
#include <future>
#include <mutex>
#include <string>
#include <vector>
#define LOG_ERR(...) ((void)0)
struct XpUiScene {};
struct XpUiRect {short x,y,w,h;};
constexpr int XP_UI_CATALOG_DOWNLOADING=1;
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
 struct {int mode=0;} paintState;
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
 void rustPublished() {}
 void rejectRustScene() {sceneFailed=true;publication.ready=false;}
 void publishRustScene(const XpUiScene&){rustPublished();publication.ready=true;}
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
        source = method((ROOT/'src/activities/plugins/PluginCatalogActivity.cpp').read_text(), '::pollAuth(')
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

    def test_sdk_long_press_routes_only_published_rows(self):
        cpp = (ROOT/'src/activities/CatalogUiActivity.cpp').read_text()
        source = method(cpp, '::updateRust(') + '\n' + method(cpp, '::rustPublished(')
        fixture = r"""
#include <cassert>
#include "xp_ui_catalog.h"
XpUiInput received{};
extern "C" void xp_ui_catalog_publish(XpUiCatalogState*,const XpUiListState*,int32_t) {}
extern "C" uint8_t xp_ui_catalog_hit(const XpUiCatalogHits*,int16_t x,int16_t,XpUiInteraction* hit) {
 if(x<0 || x==500)return 0;hit->action=x<100?1:XP_UI_CATALOG_SEARCH;hit->value=4;return 1;
}
extern "C" XpUiEffect xp_ui_catalog_update(XpUiCatalogState* state,const XpUiInput* input,uint16_t,uint8_t,uint8_t){
 received=*input;XpUiEffect effect{};
 if(state->popup && !input->action && (input->touch_flags & XP_UI_TOUCH_RELEASED)){state->popup=0;effect.invalidate=1;}
 if(input->action==XP_UI_CATALOG_UNINSTALL && input->touch_flags) {effect.kind=XP_UI_CATALOG_UNINSTALL;effect.value=input->value;}
 return effect;
}
struct CatalogUiActivity {
 bool sceneFailed=false,touchActivated=false,rejectedTouch=false;uint16_t rejectedButtons=0;
 struct {bool ready=true;} publication;
 XpUiCatalogState ui{},paintState{};XpUiCatalogHits publishedHits{},nextHits{};XpUiListState next{};
 void rustPublished();
 int listCount(){return 8;}bool hasSearch(){return true;}uint8_t pageLinks(){return 0;}
 XpUiEffect updateRust(const XpUiInput&);
};
""" + source + r"""
int main(){CatalogUiActivity a;XpUiInput input{};input.action=XP_UI_CATALOG_UNINSTALL;
 input.touch_flags=XP_UI_TOUCH_RELEASED;input.touch_x=20;
 auto effect=a.updateRust(input);assert(effect.kind==XP_UI_CATALOG_UNINSTALL && effect.value==4 && a.touchActivated);
 for(int x:{-1,200}){input.touch_x=x;effect=a.updateRust(input);assert(effect.kind==XP_UI_EFFECT_NONE && !received.touch_flags);}
 input.touch_x=20;a.ui.popup=1;effect=a.updateRust(input);assert(effect.kind==XP_UI_EFFECT_NONE && !received.touch_flags);
 a.ui.popup=0;a.publication.ready=false;effect=a.updateRust(input);assert(effect.kind==XP_UI_EFFECT_NONE && !received.touch_flags);
 a.rustPublished();a.publication.ready=true;effect=a.updateRust(input);assert(effect.kind==XP_UI_CATALOG_UNINSTALL);
 a.ui.popup=1;input.action=0;input.touch_x=500;effect=a.updateRust(input);assert(effect.invalidate && a.touchActivated && !a.ui.popup);
}
"""
        self.compile_run(fixture)


    def compile_run(self, source, sanitize=False):
        with tempfile.TemporaryDirectory() as directory:
            path = pathlib.Path(directory)/'fixture.cpp';path.write_text(source)
            binary = path.with_suffix('')
            subprocess.run(['c++'] + (['-fsanitize=address,undefined','-fno-omit-frame-pointer'] if sanitize else []) + ['-std=c++20','-pthread','-include','initializer_list','-I'+str(ROOT/'rust/crates/xp-ffi/include'),str(path),'-o',str(binary)],check=True)
            subprocess.run([str(binary)],check=True,timeout=5)

if __name__ == '__main__': unittest.main()
