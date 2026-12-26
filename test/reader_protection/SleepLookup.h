#pragma once

#include <xp_xtc_image.h>

extern "C" uint8_t xp_app_test_sleep_lookup(const XpAppResources*, const XpEpubLeaves*, XpAppText, const XpSleepCover*,
                                            void* (*)(XpAppText, XpAppText), void (*)(void*), XpAppTextSink);

// Only the cache hit may run. Unexpected opens use the aborting host stubs.
extern "C" bool xp_xtc_image_exists(void*) { return true; }

namespace sleep_lookup {
enum class Cache { Current, Move, Unreadable, RemoveFailed, RenameFailed };
enum class Result : uint8_t { Ready, Unavailable, LoadFailed, ConversionFailed };
static Cache state;
static std::string path, cache, output, bytes;
static bool live, refuseCodec;
static std::vector<std::string> events;
static decltype(leaves.file_open_read) readFile;
static const std::string legacy = "/.crosspoint/epub_42", current = legacy + "_200_17";

Result lookup(const std::string& source, XpSleepCover request) {
  path = source;
  output.clear();
  bytes.clear();
  events.clear();
  sleepAttempts = 0;
  expectedSleep = request;
  auto result = xp_app_test_sleep_lookup(
      &resources, &leaves, wire(path), &request,
      [](XpAppText book, XpAppText resolved) -> void* {
        assert(!live && owned(book) == path && owned(resolved) == cache);
        events.push_back("loan");
        if (refuseCodec) return nullptr;
        live = true;
        return &bytes;
      },
      [](void* context) {
        assert(live && context == &bytes && !extracted);
        if (protection_test::liveBook) assert(__asan_address_is_poisoned(protection_test::liveBook));
        live = false;
        events.push_back("release");
      },
      [](void*, XpAppText value) -> uint8_t {
        assert(!live && output.empty());
        output = owned(value);
        events.push_back("paint");
        return 1;
      });
  assert(!live && output.empty() == (result != 0));
  return static_cast<Result>(result);
}

void reflowable(const std::string& source, const std::string& expected) {
  const auto saved = leaves;
  const auto exists = resources.path_exists;
  readFile = leaves.file_open_read;
  static XpClippingPhysical physical;
  poison(physical);
  physical.open = [](XpAppText name, XpClippingOpenMode mode) -> void* {
    assert(owned(name) == path && mode == XP_CLIPPING_OPEN_READ);
    events.push_back("open");
    if (state == Cache::Unreadable) return nullptr;
    return readFile(name, wire("SLP"));
  };
  physical.identity = [](void*, uint32_t* modified) -> uint64_t {
    events.push_back("identity");
    *modified = 17;
    return 200;
  };
  leaves.clipping_physical = &physical;
  leaves.native_path_hash = [](XpAppText name) -> uint64_t {
    assert(owned(name) == path);
    events.push_back("hash");
    return 42;
  };
  resources.path_exists = [](XpAppText name) -> uint8_t {
    const auto file = owned(name);
    events.push_back(file);
    return file == legacy || file == legacy + "/sections" || (file == current && state == Cache::Current);
  };
  leaves.path_remove_tree = [](XpAppText name) -> uint8_t {
    assert(owned(name) == legacy + "/sections");
    events.push_back("remove");
    return state != Cache::RemoveFailed;
  };
  leaves.path_rename = [](XpAppText from, XpAppText to) -> uint8_t {
    assert(owned(from) == legacy && owned(to) == current);
    events.push_back("rename");
    return state != Cache::RenameFailed;
  };
  leaves.file_open_read = [](XpAppText name, XpAppText origin) -> void* {
    if (owned(name).starts_with("/.crosspoint/")) {
      assert(owned(name) == cache + "/book.bin");
      events.push_back("metadata");
      return readFile(wire(path + ".cache/book.bin"), origin);
    }
    return readFile(name, origin);
  };
  const XpSleepCover crop{true, false, false};
  assert(lookup("", crop) == Result::Unavailable && events.empty());
  assert(lookup("unsupported.pdf", crop) == Result::Unavailable && events.empty());
  for (auto scenario : {Cache::Current, Cache::Move, Cache::Unreadable, Cache::RemoveFailed, Cache::RenameFailed}) {
    state = scenario;
    cache = state == Cache::Current || state == Cache::Move ? current : legacy;
    std::vector<std::string> order{"hash", "open"};
    if (state != Cache::Unreadable) order.push_back("identity");
    order.push_back(state == Cache::Unreadable ? legacy + "_0_0" : current);
    if (state != Cache::Current) order.push_back(legacy);
    if (state != Cache::Current && state != Cache::Unreadable) {
      order.insert(order.end(), {legacy + "/sections", "remove"});
      if (state != Cache::RemoveFailed) order.push_back("rename");
    }
    order.push_back("loan");
    refuseCodec = true;
    assert(lookup(source, crop) == Result::LoadFailed);
    assert(events == order && bytes.empty() && !sleepAttempts);
    refuseCodec = false;
    order.push_back("metadata");
    if (source.ends_with(".txt")) order.push_back(cache + "/html/0.html");
    order.insert(order.end(), {"release", "paint"});
    cachedCover = true;
    for (bool cropped : {false, true})
      for (bool original : {false, true}) {
        assert(lookup(source, {cropped, original, false}) == Result::Ready);
        assert(events == order && bytes.empty() && sleepAttempts == 1);
        assert(output == cache + (original ? "/cover_original_lv004488ff" : "/cover_legacy_v2") +
                             (cropped ? "_crop.bmp" : ".bmp"));
      }
    cachedCover = false;
    assert(lookup(source, crop) == Result::ConversionFailed);
    order.pop_back();
    assert(events == order && bytes == expected && sleepAttempts == 1);
  }
  if (!source.ends_with(".txt")) {
    run(false, source, 0, 0, 0, 1800002000);
    protection_test::liveBook = nullptr;
    assert(lookup(source, crop) == Result::LoadFailed && !sleepAttempts && events.back() == "release");
  }
  leaves = saved;
  resources.path_exists = exists;
}

static void* (*storage)(void*, void**, const void**);

extern "C" void* xp_home_parser(void** owner, const void** services) {
  assert(storage);
  return storage(nullptr, owner, services);
}
extern "C" void xp_home_release_parser(void* parser) {
  assert(storage && parser);
  storage(parser, nullptr, nullptr);
}

void xtc(const std::string& source) {
  const auto hash = leaves.native_path_hash;
  static XpXtcOwnerStorage owner;
  static XpXtcLeaves parser;
  static XpXtcImageLeaves image;
  static HalFile file;
  poison(parser);
  poison(image);
  parser.allocate = [](size_t count, uint32_t kind) {
    assert(kind == XP_XTC_ALLOC_TEXT || kind == XP_XTC_ALLOC_SHRINK);
    return static_cast<uint8_t*>(std::malloc(count));
  };
  parser.release = [](uint8_t* data, size_t) { std::free(data); };
  parser.open = [](void*, const uint8_t* name) { return file.open(reinterpret_cast<const char*>(name), "rb"); };
  parser.is_open = [](void*) { return file.isOpen(); };
  parser.close = [](void*) { file.close(); };
  parser.size = [](void*) { return file.fileSize64(); };
  parser.read = [](void*, uint8_t* dst, size_t len) { return file.read(dst, len); };
  parser.seek = [](void*, uint64_t pos) { return file.seek64(pos); };
  parser.diagnostic = [](void*, uint32_t, uint32_t, uint32_t, uint32_t, uint32_t) {};
  image.init = [](void*, const char* path) {
    assert(std::string(path) == "/.crosspoint/xtc_42/cover.bmp");
    events.push_back("generate");
  };
  image.finish = [](void*) { events.push_back("finish"); };
  static const XpHomeXtcLeaves services{&parser, &image, []() -> bool { std::abort(); }};
  leaves.native_path_hash = [](XpAppText) -> uint64_t { return 42; };
  storage = [](void* release, void** out, const void** io) -> void* {
    if (release) {
      assert(release == &file && !file.isOpen());
      live = false;
      events.push_back("release");
      return nullptr;
    }
    *out = &owner;
    *io = &services;
    live = true;
    return &file;
  };
  const XpSleepCover crop{true, true, false};
  assert(lookup(source + ".absent.XTCH", crop) == Result::LoadFailed);
  assert(events == std::vector<std::string>{"release"});
  assert(lookup(source, crop) == Result::Ready);
  assert((events == std::vector<std::string>{"generate", "finish", "release", "paint"}));
  assert(output == "/.crosspoint/xtc_42/cover.bmp");
  storage = nullptr;
  leaves.native_path_hash = hash;
}
}  // namespace sleep_lookup
