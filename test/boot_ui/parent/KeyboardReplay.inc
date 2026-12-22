struct KeyboardReplay {
  ListBandPresentation::Receipt original{};
  std::unique_ptr<void, decltype(&xp_keyboard_release_image)> image{nullptr, xp_keyboard_release_image};
  DetachedRows pixels;
  GfxRenderer::Orientation orientation;

  static bool prepare(void* raw) {
    auto& self = *static_cast<KeyboardReplay*>(raw);
    if (self.pixels) return true;
    const auto saved = renderer.getOrientation();
    renderer.setOrientation(self.orientation);
    const bool ok = xp_keyboard_image_rows(self.image.get(), &self);
    renderer.setOrientation(saved);
    return ok;
  }
  static const uint8_t* band(void* raw, int first, int count) {
    return static_cast<KeyboardReplay*>(raw)->pixels.band(first, count);
  }
  static bool capture(void* activity, PresentationSource::Use use, void* context, DetachedRows* out, bool) {
    auto* keyboard = static_cast<KeyboardHardware*>(activity);
    auto* saved = keyboard->lastKeyboard();
    auto recipe = makeUniqueNoThrow<KeyboardReplay>();
    if (!saved || !recipe) return false;
    recipe->original = *saved;
    recipe->orientation = renderer.getOrientation();
    recipe->image.reset(xp_keyboard_last_image(activity));
    if (!recipe->image || !prepare(recipe.get())) return false;
    if (out) {
      static constexpr DetachedRows::Operations ops{band, [](void* p) { delete static_cast<KeyboardReplay*>(p); },
                                                    prepare,
                                                    [](void* p) { static_cast<KeyboardReplay*>(p)->pixels.reset(); }};
      out->adopt(recipe.release(), ops);
    } else {
      PresentationRows rows{recipe.get(), [](void* p, uint8_t* dest, int first, int count) {
                              memcpy(dest, band(p, first, count), count * residentpanel::stride());
                              return true;
                            }};
      use(context, rows);
    }
    return true;
  }
};
