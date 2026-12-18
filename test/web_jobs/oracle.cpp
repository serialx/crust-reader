#include "Oracle.h"

#include <cassert>
#include <cstdlib>
#include <iostream>
#include <new>

#include "SecureHttpClient.h"
#include "esp_partition.h"
#include "network/FirmwareBoardTag.h"
#include "network/FirmwareFlasher.h"
#include "network/HttpDownloader.h"
#include "network/OtaBootSwitch.h"
#include "network/ProtectedPaths.h"

#ifndef ORACLE_NATIVE_UPDATE_DRIVER
#include "xp_ui_updates.h"

namespace firmware_flash {
static Result validateImageFile(const char* path, size_t limit) {
  struct Source {
    const char* path;
    size_t limit;
  } source{path, limit};
  XpUiUpdateState model{};
  xp_ui_updates_init(&model, XP_UI_UPDATE_SD, 0);
  XpUiFirmware binding{.activity = &source,
                       .lock = [](void*, bool) {},
                       .validate =
                           [](void* owner, void* storage, XpImageValidation* job) {
                             const auto& input = *static_cast<Source*>(owner);
                             prepareValidation(storage, job, input.path, input.limit);
                             return true;
                           },
                       .destroy = destroy};
  xp_ui_updates_result(&model, XP_UI_UPDATE_PICKED, 0, 1, &binding);
  return static_cast<Result>(binding.result);
}
static Result flashFromSdPath(const char* path, ProgressCb progress, void* context, bool skip) {
  if (skip) {
    // Only the standalone engine oracle exercises the non-removable input case.
    uint64_t storage[24];
    XpImageWrite job{};
    prepareWrite(storage, &job, path, progress, context);
    const auto result = xp_flash_run(&job.api, true, &job.boot);
    destroy(storage);
    return static_cast<Result>(result);
  }
  struct Source {
    const char* path;
    ProgressCb progress;
    void* context;
  } source{path, progress, context};
  XpUiUpdateState model{};
  xp_ui_updates_init(&model, XP_UI_UPDATE_SD, 0);
  xp_ui_updates_notify(&model, XP_UI_UPDATE_VALIDATED, 1, 0);
  XpUiFirmware binding{.activity = &source,
                       .lock = [](void*, bool) {},
                       .write =
                           [](void* owner, void* storage, XpImageWrite* job) {
                             const auto& input = *static_cast<Source*>(owner);
                             prepareWrite(storage, job, input.path, input.progress, input.context);
                           },
                       .destroy = destroy};
  xp_ui_updates_result(&model, XP_UI_UPDATE_CONFIRMED, 0, 0, &binding);
  return static_cast<Result>(binding.result);
}
}  // namespace firmware_flash

#endif

static void* trackedAllocation = nullptr;
void* operator new[](size_t n, const std::nothrow_t&) noexcept {
  oracle::record("allocate %zu", n);
  if (oracle::fault == "oom") return nullptr;
  trackedAllocation = malloc(n);
  return trackedAllocation;
}
void operator delete[](void* p) noexcept {
  if (p == trackedAllocation && p) {
    oracle::record("free");
    trackedAllocation = nullptr;
  }
  free(p);
}
void operator delete[](void* p, size_t) noexcept { ::operator delete[](p); }
namespace ota_boot {
#ifdef ORACLE_NATIVE_BOOT_SWITCH
bool switchTo(const esp_partition_t*) {
  oracle::record("switch");
  return oracle::fault != "switch";
}
#else
// Keep the original switch trace while checking the physical calls inside it.
// Two empty slots and an OTA_1 destination require sequence 2 in slot zero.
static unsigned step;
static size_t bootOperation(void* opaque, XpBootOperation op, size_t off, uint8_t* bytes, size_t len) {
  const auto& ctx = *static_cast<const Context*>(opaque);
  if (ctx.dest != &oraclePartition) std::abort();
  switch (op) {
    case XP_BOOT_FIND:
      if (step++ != 0) std::abort();
      oracle::record("switch");
      return oracle::fault != "switch";
    case XP_BOOT_SIZE:
      if (step++ != 1) std::abort();
      return 8192;
    case XP_BOOT_READ:
      if ((step != 2 && step != 3) || off != (step - 2) * 4096 || len != 32) std::abort();
      ++step;
      memset(bytes, 0xff, len);
      return 1;
    case XP_BOOT_ERASE:
      if (step++ != 4 || off != 0 || len != 4096) std::abort();
      return 1;
    case XP_BOOT_WRITE:
      if (step++ != 5 || off != 0 || len != 32 || bytes[0] != 2) std::abort();
      return 1;
  }
  std::abort();
}
XpBootServices services(Context& ctx) {
  step = 0;
  return {&ctx, bootOperation, nullptr};
}
#endif
}  // namespace ota_boot
static void dump(const std::string& name) {
  std::cout << "CASE " << name << '\n';
  for (const auto& l : oracle::trace) std::cout << l << '\n';
  for (const auto& [p, b] : oracle::files)
    std::cout << "FILE " << p << ' ' << b.size() << ' ' << oracle::hash(b.data(), b.size()) << '\n';
}
static std::vector<uint8_t> firmware(bool sha = false) {
  std::vector<uint8_t> b(65536 + (sha ? 32 : 0), 0);
  b[0] = 0xe9;
  b[1] = 1;
  b[12] = 5;
  b[23] = sha;
  const unsigned len = 65500;
  memcpy(b.data() + 28, &len, 4);
  for (size_t i = 32; i < 65532; ++i) b[i] = uint8_t(i);
  uint8_t checksum = 0xef;
  for (size_t i = 32; i < 65532; ++i) checksum ^= b[i];
  b[65535] = checksum;
  if (sha) {
    unsigned h = oracle::hash(b.data(), 65536);
    for (size_t i = 0; i < 32; ++i) b[65536 + i] = uint8_t(h >> (8 * (i % 4)));
  }
  return b;
}
#ifndef ORACLE_NATIVE_UPDATE_DRIVER
// The picker and confirmation share one screen. Neither the file nor the
// validation result may serve as a loan across the confirmation dialog.
static void changedMediaAtConfirmation() {
  using firmware_flash::Result;
  for (bool removed : {false, true}) {
    oracle::reset();
    oracle::files["/fw.bin"] = firmware();
    XpUiUpdateState model{};
    xp_ui_updates_init(&model, XP_UI_UPDATE_SD, 0);
    bool locked = false;
    XpUiFirmware binding{.activity = &locked,
                         .mutex = &locked,
                         .lock =
                             [](void* owner, bool acquire) {
                               auto& held = *static_cast<bool*>(owner);
                               assert(held != acquire);
                               held = acquire;
                             },
                         .validate =
                             [](void* owner, void* storage, XpImageValidation* job) {
                               assert(!*static_cast<bool*>(owner));
                               firmware_flash::prepareValidation(storage, job, "/fw.bin", oraclePartition.size);
                               return true;
                             },
                         .write =
                             [](void* owner, void* storage, XpImageWrite* job) {
                               assert(!*static_cast<bool*>(owner));
                               firmware_flash::prepareWrite(
                                   storage, job, "/fw.bin", [](size_t, size_t, void*) { std::abort(); }, nullptr);
                             },
                         .destroy = firmware_flash::destroy};
    xp_ui_updates_result(&model, XP_UI_UPDATE_PICKED, 0, 1, &binding);
    assert(!locked && binding.result == static_cast<unsigned>(Result::OK));
    assert(std::count(oracle::trace.begin(), oracle::trace.end(), "close /fw.bin") == 1);
    xp_ui_updates_notify(&model, XP_UI_UPDATE_VALIDATED, 1, 0);

    oracle::trace.clear();
    if (removed) {
      oracle::files.clear();
    } else {
      oracle::files.at("/fw.bin")[12] = 9;  // Same size, wrong chip.
    }
    xp_ui_updates_result(&model, XP_UI_UPDATE_CONFIRMED, 0, 0, &binding);
    assert(!locked && binding.result == static_cast<unsigned>(removed ? Result::OPEN_FAIL : Result::BAD_CHIP));
    std::erase_if(oracle::trace, [](const auto& line) { return line.starts_with("ERR FLASH "); });
    const std::vector<std::string> missing{"partition", "open /fw.bin 0 0"};
    const std::vector<std::string> swapped{"partition", "open /fw.bin 0 1", "read 24 24 389070014", "close /fw.bin"};
    assert(oracle::trace == (removed ? missing : swapped));
  }
}
#endif

int main() {
#ifndef ORACLE_NATIVE_UPDATE_DRIVER
  changedMediaAtConfirmation();
#endif
  for (bool sha : {false, true})
    for (int mutation = 0; mutation < 15; ++mutation) {
      oracle::reset();
      auto b = firmware(sha);
      switch (mutation) {
        case 1:
          b[0] = 0;
          break;
        case 2:
          b[12] = 9;
          break;
        case 3:
          b[31] = 255;
          break;
        case 4:
          b[65535] ^= 1;
          break;
        case 5:
          b.pop_back();
          break;
        case 6:
          b.resize(50);
          break;
        case 7:
          memcpy(b.data() + 100, "CROSSPOINT-BOARD-V1:sticky;", 26);
          break;
        case 8:
          oracle::fault = "open";
          break;
        case 9:
          oracle::fault = "read";
          break;
        case 10:
          oracle::fault = "oom";
          break;
        case 11:
          b.back() ^= 1;
          break;
        case 12:
          b[1] = 2;
          break;
        case 13:
          oracle::fault = "header-read";
          break;
      }
      oracle::files["/fw.bin"] = b;
      auto r = firmware_flash::validateImageFile("/fw.bin", mutation == 14 ? 4096 : 131072);
      oracle::record("result %s", firmware_flash::resultName(r));
      dump("validate-" + std::to_string(sha) + "-" + std::to_string(mutation));
    }
  for (const char* fault : {"", "open", "read", "partition", "erase", "partition-write", "switch", "oom"})
    for (bool skip : {false, true}) {
      oracle::reset();
      oracle::files["/fw.bin"] = firmware();
      oracle::fault = fault;
      auto r = firmware_flash::flashFromSdPath(
          "/fw.bin", [](size_t n, size_t total, void*) { oracle::record("progress %zu %zu", n, total); }, nullptr,
          skip);
#ifndef ORACLE_NATIVE_BOOT_SWITCH
      const unsigned expectedSteps = oracle::fault.empty() ? 6 : oracle::fault == "switch" ? 1 : 0;
      if (ota_boot::step != expectedSteps) std::abort();
#endif
      oracle::record("result %s", firmware_flash::resultName(r));
      dump(std::string("flash-") + fault + "-" + std::to_string(skip));
    }
  for (const auto& tag :
       std::vector<std::string>{"x4", "sticky", "", "abcdefghijklmnopqrstuvw", "abcdefghijklmnopqrstuvwx", "x4\x01"})
    for (size_t split = 1; split < 30; ++split) {
      oracle::reset();
      std::string data = "prefixCCROSSPOINT-BOARD-V1:" + tag + ";CROSSPOINT-BOARD-V1:x4;";
      board_tag::Scanner scan;
      for (size_t i = 0; i < data.size(); i += split)
        scan.feed(reinterpret_cast<const uint8_t*>(data.data() + i), std::min(split, data.size() - i));
      oracle::record("tag %d %s", scan.mismatch(), scan.foundName());
      dump("tag-" + tag + "-" + std::to_string(split));
    }
  for (int kind = 0; kind < 5; ++kind)
    for (int scenario = 0; scenario < 19; ++scenario) {
      oracle::reset();
      oracle::responses = {oracle::Response{}};
      oracle::responseIndex = 0;
      bool cancel = scenario == 8;
      auto& r = oracle::responses[0];
      std::string url = "https://host/file";
      if (scenario == 1) {
        r.known = false;
        r.chunks = {"a", "bc", "def"};
      }
      if (scenario == 2) {
        r.status = 401;
        r.chunks = {"denied"};
      }
      if (scenario == 3) {
        r.status = 403;
      }
      if (scenario == 4) {
        r.status = 500;
      }
      if (scenario == 5) {
        r.chunks = {"abc"};
        r.complete = false;
        oracle::Response next;
        next.status = 206;
        next.chunks = {"def"};
        next.length = 3;
        next.range = "bytes 3-5/6";
        oracle::responses.push_back(next);
      }
      if (scenario == 6) {
        r.status = 302;
        r.location = "https://other/file";
        oracle::responses.push_back({});
      }
      if (scenario == 7) {
        r.chunks.clear();
        r.length = 0;
      }
      if (scenario == 9) oracle::fault = "write";
      if (scenario == 10) oracle::fault = "replace";
      if (scenario == 11) url = "bad";
      if (scenario == 12) {
        r.chunks = {std::string(5000, 'x')};
        r.length = 5000;
      }
      if (scenario == 13) {
        r.chunks = {"abc"};
        r.complete = false;
        oracle::responses.push_back({});
      }
      if (scenario == 14) {
        r.chunks.clear();
        r.complete = false;
        oracle::responses = {r, r, r};
      }
      if (scenario == 15) {
        r.status = -1;
        r.chunks.clear();
      }
      if (scenario == 16) {
        r.status = 302;
        r.location = "https://host/again";
        oracle::responses = std::vector<oracle::Response>(7, r);
      }
      if (scenario == 17) {
        r.known = false;
        r.complete = false;
        r.chunks = {"abc"};
        oracle::Response next;
        next.status = 206;
        next.range = "bytes 3-5/6";
        next.chunks = {"def"};
        next.length = 3;
        oracle::responses.push_back(next);
      }
      if (scenario == 18) {
        r.delayMs = 60001;
        r.chunks = {"abc"};
        r.complete = false;
        oracle::responses.push_back({});
      }
      std::string output;
      int status = -7;
      bool ok = false;
      auto sink = [&](const uint8_t* p, size_t n) {
        oracle::record("sink %zu %u", n, oracle::hash(p, n));
        output.append(reinterpret_cast<const char*>(p), n);
        return scenario != 9;
      };
      auto progress = [](size_t n, size_t total) { oracle::record("progress %zu %zu", n, total); };
      if (kind == 0) {
        auto result = HttpDownloader::downloadToFile(url, "/book", progress, &cancel, "user", "pass",
                                                     {{"X-Test", "value"}}, scenario == 6);
        oracle::record("result %d", result);
      }
      if (kind == 1) {
        auto result = HttpDownloader::postToFile(url, "payload", "custom/type", "/book", progress, &cancel);
        oracle::record("result %d", result);
      }
      if (kind == 2) {
        ok = HttpDownloader::fetchUrl(url, sink, "user", "pass", {{"X-Test", "value"}});
        oracle::record("ok %d", ok);
      }
      if (kind == 3) {
        HttpDownloader::FetchOptions options;
        options.username = "user";
        options.password = "pass";
        options.bearer = "token";
        options.accept = "json";
        options.acceptLanguage = "en";
        options.headers = {{"X-Test", "value"}};
        options.captureErrorBody = true;
        options.statusOut = &status;
        ok = HttpDownloader::fetchUrl(url, sink, options);
        oracle::record("ok %d status %d", ok, status);
      }
      if (kind == 4) {
        ok = HttpDownloader::postForm(url, "payload", output, &status);
        oracle::record("ok %d status %d", ok, status);
      }
      oracle::record("last %d %d output %zu %u", HttpDownloader::lastStatus(), HttpDownloader::lastAnswerRedirected(),
                     output.size(), oracle::hash(reinterpret_cast<const uint8_t*>(output.data()), output.size()));
      dump("http-" + std::to_string(kind) + "-" + std::to_string(scenario));
    }
  for (const char* p : {"/", "/.crosspoint/wifi.json", "//.crosspoint/./wifi.json.", "/a/../.crosspoint/opds.json",
                        "/CROSSP~1/WIFI~1.JSO", "/a/b/IMG~1.JPG", "/.fonts/a", "/a/../../.crosspoint/koreader.json",
                        "/ .crosspoint / wifi.json.backup"}) {
    oracle::reset();
    oracle::record("protected %d plugin %d", protectedpaths::isSensitivePath(p), protectedpaths::isPluginPath(p));
    dump(p);
  }
  unsigned random = 1234567;
  const char* pieces[] = {"/", "..", ".", ".crosspoint", "wifi.json", "opds.json", "koreader.json", "a~1",
                          " ", ". ", "b"};
  for (int i = 0; i < 512; ++i) {
    std::string path;
    for (int j = 0; j < 8; ++j) {
      random = random * 1664525u + 1013904223u;
      path += pieces[random % 11];
      random = random * 1664525u + 1013904223u;
      if (random & 1) path += '/';
    }
    oracle::reset();
    oracle::record("protected %d plugin %d", protectedpaths::isSensitivePath(path.c_str()),
                   protectedpaths::isPluginPath(path));
    dump(path);
  }
}
