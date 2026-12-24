#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
namespace {
struct SimpleBands {
  XpUiScene scene;
  ListBandPresentation frame;
  XpUiPaint resources;
  uint32_t headerId = UINT32_MAX;
  const char* title = nullptr;
  const char* trailing = nullptr;
  const char* name = nullptr;
  SimpleBands(GfxRenderer& renderer, const XpUiScene& view, XpUiPaint paint)
      : scene(view), frame(renderer, scene), resources(paint) {}

  static uint8_t valid(void* p, uint32_t id, uint32_t generation) {
    const auto& r = static_cast<SimpleBands*>(p)->resources;
    return r.resource_valid && r.resource_valid(r.context, id, generation);
  }
  static bool freeze(void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    auto& owner = *static_cast<SimpleBands*>(p);
    if (c.resource == owner.headerId) return frame.screenHeader(c, clip, owner.title, owner.trailing, true);
    const auto& r = owner.resources;
    // The owner resolves the original labels, key definitions, and mapped footer clip during capture.
    return r.resource && frame.stamp(r.resource, r.context, c, clip);
  }
  bool prepare() {
    const XpUiPaint bindings{this, nullptr, nullptr, valid, nullptr};
    return frame.prepare(bindings, freeze, true);
  }
};

#ifndef XP_HOME_BAND_TEST
// The screen supplies the stable slot and its Rust replay binding. As for
// reader lists, a delivery borrows the rebuilt scene without installing it.
struct SimpleDelivery {
  PresentationSource::Use visit;
  void* context;
  DetachedRows* out;
  bool repeat;
  bool delivered;
};

struct SimpleBinding {
  void* slot;
  PresentationSource::Replay replay;
  SimpleDelivery* delivery;
};
static_assert(sizeof(SimpleBinding) == 12 && sizeof(SimpleDelivery) == 16 && offsetof(SimpleDelivery, repeat) == 12);
static_assert(sizeof(ListBandPresentation::Receipt) == 52 && alignof(ListBandPresentation::Receipt) == 4);
#endif
}  // namespace

#ifndef XP_HOME_BAND_TEST
// The Rust interval dialog copies the suspended settings list below it.
extern "C" bool xp_native_dialog_underlay(const PresentationSource* source, DetachedRows* out) {
  return RustActivityAdapter::captureDialogUnderlay(source, *out);
}

// Without a heading, forget the record in `layout`. The viewer owns the returned frame until delivery or
// installation.
extern "C" const void* xp_native_dialog_begin(void* layout, const char* heading, const char* body, uint8_t selection,
                                              DetachedRows*) {
  if (heading) return prepareConfirmationFrame(renderer, mappedInputManager, heading, body, selection).release();
  const auto* source = renderer.presentationSource();
  if (!source || static_cast<const void*>(source) != layout) return source;
  renderer.forgetPresentation(source);
  return nullptr;
}
#endif

#ifndef XP_HOME_BAND_TEST
extern "C" bool xp_native_simple_current(void* slot) { return renderer.presentationSource() == slot; }
#endif

void* xp_native_simple_band_prepare(XpSimpleScreen screen, const void* value, size_t length, const XpUiScene* scene,
                                    const XpUiPaint* resources, void* operands) {
#ifndef XP_HOME_BAND_TEST
  if (screen == XP_SIMPLE_VIEWER) return viewer::prepare(operands, length) ? operands : nullptr;
#endif
  const auto* title = static_cast<const char*>(value);
  if (!display.usesBandPath() || !scene->command_count || scene->commands[0].kind != XP_UI_CLEAR) return nullptr;
#ifndef XP_HOME_BAND_TEST
  if (screen == XP_SIMPLE_SPLASH) return nullptr;
#endif
  auto owner = makeUniqueNoThrow<SimpleBands>(renderer, *scene, *resources);
  if (!owner) return nullptr;
  switch (screen) {
#ifdef XP_HOME_BAND_TEST
    case XP_SIMPLE_SETTINGS_ROOT:
      owner->name = "Settings root";
      owner->headerId = 0x80000001u;
      owner->title = tr(STR_SETTINGS_TITLE);
      owner->trailing = CROSSPOINT_VERSION;
      break;
    case XP_SIMPLE_NETWORK_MODES:
      owner->name = "Network modes";
      owner->headerId = XP_UI_NETWORK_HEADER;
      owner->title = tr(STR_FILE_TRANSFER);
      break;
    case XP_SIMPLE_WIFI:
      owner->name = "Wi-Fi";
      owner->headerId = XP_UI_WIFI_HEADER;
      owner->title = tr(STR_WIFI_NETWORKS);
      owner->trailing = title;
      break;
#endif
    default:
      return nullptr;
  }
  if (!owner->prepare() || !owner->frame.install()) return nullptr;
  return owner.release();
}

void xp_native_simple_band_release(void* ptr) {
  auto* owner = static_cast<SimpleBands*>(ptr);
#ifndef XP_HOME_BAND_TEST
  owner->frame.publishRecord();
#endif
  if (owner->name) LOG_INF("FBF", "%s bands=%u", owner->name, owner->frame.bands());
  delete owner;
}
#endif
