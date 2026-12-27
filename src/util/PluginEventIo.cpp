#include <Arduino.h>
#include <HalStorage.h>
#include <Logging.h>
#include <WString.h>
#include <esp_heap_caps.h>
#include <esp_random.h>
#include <time.h>
#include <xp_plugin.h>

#include <cstdio>
#include <cstring>
#include <memory>
#include <new>
#include <string>

#include "PluginEvents.h"
#include "components/UITheme.h"

extern GfxRenderer renderer;

namespace {

XpPluginSpan span(const std::string& s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
XpPluginSpan span(const char* s) { return {reinterpret_cast<const uint8_t*>(s), s ? strlen(s) : 0}; }
// Static subscription table: one slot per installed plugin that declares an
// "events" section. Rebuilt on the loop task; sized for a full
// plugin list screen, not a marketplace.
constexpr size_t MAX_EVENT_PLUGINS = XP_PLUGIN_MAX_EVENT_PLUGINS;
using Subscriber = XpPluginSubscriber;
static_assert(static_cast<size_t>(pluginevents::Event::COUNT) == XP_PLUGIN_EVENT_COUNT);
Subscriber subscribers[MAX_EVENT_PLUGINS]{};
}  // namespace

#ifdef ARDUINO
namespace {
struct Outbox {
  std::string path;
  HalFile file;
};
struct Document {
  std::string text;
  HalFile file;
};
// Match plugin/document.rs. The host-only metadata adapter has its own larger slot.
static_assert(sizeof(Document) <= 12 * sizeof(uintptr_t) && alignof(Document) <= 8);
static_assert(sizeof(String) <= sizeof(XpPluginEventStorage) && alignof(String) <= 8);
static_assert(sizeof(Outbox) <= sizeof(XpPluginAppendStorage) && alignof(Outbox) <= 8);
}  // namespace

extern "C" {
uint32_t xp_event_nonce() {
  static const uint32_t nonce = esp_random();
  return nonce;
}
int64_t xp_event_clock() { return time(nullptr); }
void xp_event_line_init(void* slot) { new (slot) String; }
void xp_event_line_drop(String* line) { std::destroy_at(line); }
bool xp_event_concat(String* line, XpPluginSpan part) {
  return line->concat(reinterpret_cast<const char*>(part.data), part.len) != 0;
}
void xp_outbox_init(void* slot, const XpPluginSubscriber* sub) {
  new (slot) Outbox{std::string(sub->dir) + "/events.jsonl", {}};
}
void xp_outbox_drop(Outbox* box) { std::destroy_at(box); }
bool xp_outbox_open(Outbox* box) {
  box->file = Storage.open(box->path.c_str(), O_WRONLY | O_CREAT | O_APPEND);
  return box->file && box->file.isOpen();
}
void xp_outbox_close(Outbox* box) { box->file.close(); }
void xp_outbox_remove(Outbox* box) { Storage.remove(box->path.c_str()); }
uint64_t xp_outbox_size(Outbox* box) { return box->file.fileSize64(); }
size_t xp_outbox_write(Outbox* box, const String* line) {
  return box->file.write(reinterpret_cast<const uint8_t*>(line->c_str()), line->length());
}
void xp_outbox_rollback(Outbox* box, uint64_t before) { box->file.truncate(before); }
void xp_outbox_flush(Outbox* box) { box->file.flush(); }

size_t xp_native_plugin_metadata(void* slot, const char* tag, const char* path) {
  auto& file = (new (slot) Document)->file;
  if (!Storage.openFileForRead(tag, path, file) || file.isDirectory()) return 0;
  return file.fileSize();
}
XpPluginBuffer xp_plugin_doc_read(Document* doc, size_t size) {
  doc->text.resize(size);
  auto* data = doc->text.data();
  return {reinterpret_cast<uint8_t*>(data), static_cast<size_t>(doc->file.read(data, size))};
}
void xp_plugin_doc_close(Document* doc) {
  if (doc->file.isOpen()) doc->file.close();
}
void* xp_plugin_doc_text(Document* doc) { return &doc->text; }
void xp_plugin_doc_drop(Document* doc) { std::destroy_at(doc); }
}
#endif
namespace pluginevents {

#ifndef ARDUINO
const XpPluginSubscriber* subscriptionView() { return subscribers; }
#endif

bool anySubscriber(Event e) { return xp_plugin_any(subscribers, static_cast<uint32_t>(e)); }
uint8_t subscriptionMask(const char* plugin) { return xp_plugin_mask(subscribers, span(plugin)); }
bool wantsConnectAny() { return xp_event_wants_connect(); }

#ifndef ARDUINO
#include "../../test/plugin_policy/edges/event.inc"
void emit(const Event e, const Var* vars, const size_t varCount) {
  if (!anySubscriber(e)) return;
  XpPluginEventStorage storage;
  XpPluginEmitOps ops;
  auto* sequence = eventCodec(&storage, &ops);
  ops.append = [](void* event, const Subscriber* sub, size_t size) {
    XpPluginAppendStorage file;
    XpPluginOps fileOps;
    eventAppend(&file, event, sub, &fileOps);
    xp_plugin_append(&fileOps, size);
    eventAppend(&file, nullptr, nullptr, nullptr);
  };
  static_assert(sizeof(Var) == sizeof(XpPluginVar));
  static_assert(offsetof(Var, key) == offsetof(XpPluginVar, key));
  static_assert(offsetof(Var, value) == offsetof(XpPluginVar, value));
  xp_plugin_emit(subscribers, sequence, static_cast<uint32_t>(e), reinterpret_cast<const XpPluginVar*>(vars), varCount,
                 &ops);
  eventCodec(&storage, nullptr);
}

#endif
void drain(const GfxRenderer* display, size_t lines, DrainLimits limits) {
  xp_event_drain(display != nullptr, lines, limits.maxAttempts, limits.maxElapsedMs);
}
}  // namespace pluginevents

extern "C" {
uint32_t xp_event_now() { return millis(); }
const XpPluginSubscriber* xp_event_table() { return subscribers; }
XpPluginSpan xp_event_file(void* storage, const char* path, size_t limit) {
  static_assert(sizeof(std::string) <= 8 * sizeof(uintptr_t) && alignof(std::string) <= 8);
  if (!path) {
    std::destroy_at(static_cast<std::string*>(storage));
    return {};
  }
  auto& value = *new (storage) std::string;
  return Storage.readBoundedFile(limit == 2048 ? "PHTP" : "PEVT", path, limit, value) ? span(value) : XpPluginSpan{};
}
bool xp_event_write(const char* path, XpPluginSpan data) {
  String text;
  return text.concat(reinterpret_cast<const char*>(data.data), data.len) && Storage.writeFile(path, text);
}
bool xp_event_exists(const char* path) { return Storage.exists(path); }
void xp_event_remove(const char* path) { Storage.remove(path); }
bool xp_event_rename(const char* from, const char* to) { return Storage.rename(from, to); }
}
