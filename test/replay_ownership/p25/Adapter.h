// Native services for the Rust dialog record. At activation this text replaces DialogFrame,
// DialogPresentation and the dialog part of xp_native_dialog_begin. The test compiles it
// next to the code it replaces.

// Lent by Rust for one call. The slot begins with the native receipt, the rest is private to Rust.
struct DialogBinding {
  SimpleBinding source;
  const void* parent;
  uint8_t (*describe)(const void* slot, uint32_t resource, const char** labels);
};
static_assert(offsetof(DialogBinding, parent) == sizeof(SimpleBinding));

static bool captureDialogParent(bool reader, const void* parent, DetachedRows& rows, bool repeat) {
  return reader ? captureRestoredPercentPage(parent, rows, repeat)
                : RustActivityAdapter::captureDialogUnderlay(static_cast<const PresentationSource*>(parent), rows);
}

static bool describeDialog(void* p, const XpUiCommand& command, SleepListLeaf& leaf) {
  enum Shape : uint8_t { Refused, Text, DeleteIcon, UtilityFooter, ReaderFooter, KeypadFooter };
  const auto& dialog = *static_cast<const DialogBinding*>(p);
  auto& s = leaf.labels;
  MappedInputManager::Labels mapped;
  switch (dialog.describe(dialog.source.slot, command.resource, s)) {
    case Text:
      return true;
    case DeleteIcon:
      leaf.kind = SleepListLeaf::Kind::Icon;
      leaf.icon = freeink::ui::lucideDeleteIcon28();
      return true;
    case UtilityFooter:
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.custom = [](GfxRenderer&, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                       const SleepListLeaf& leaf) {
        return frame.stamp(
            [](void* raw, const XpGlyphTarget*, const XpUiCommand*, XpUiRect clip) {
              const auto& leaf = *static_cast<const SleepListLeaf*>(raw);
              XpAppText labels[4]{};
              for (unsigned i = 0; i < 4; ++i) {
                if (leaf.labels[i])
                  labels[i] = {reinterpret_cast<const uint8_t*>(leaf.labels[i]), strlen(leaf.labels[i])};
              }
              drawReaderUtilityFooter(renderer, mappedInputManager, clip, labels);
            },
            const_cast<SleepListLeaf*>(&leaf), c, clip);
      };
      return true;
    case ReaderFooter:
      mapped = mappedInputManager.mapLabels(s[0], s[1], s[2], s[3]);
      break;
    case KeypadFooter:
      mapped = mappedInputManager.mapDirectionalLabels(s[0], s[1], "<", ">", "^", "v");
      break;
    default:
      return false;
  }
  leaf.kind = SleepListLeaf::Kind::Footer;
  s[0] = mapped.btn1;
  s[1] = mapped.btn2;
  s[2] = mapped.btn3;
  s[3] = mapped.btn4;
  return true;
}

// Called before the dispatcher needs a frame. The visitor runs while the parent rows are held.
[[gnu::noinline]] static void* deliverDialog(const XpUiScene& scene, DialogBinding& dialog, bool reader) {
  auto& rows = *dialog.source.delivery;
  const auto& receipt = *static_cast<const ListBandPresentation::Receipt*>(dialog.source.slot);
  DetachedRows base, result;
  if ((dialog.parent && !captureDialogParent(reader, dialog.parent, base, rows.repeat)) ||
      !captureSleepList(renderer, scene.commands, scene.command_count, receipt, &dialog, describeDialog, result,
                        base ? &base : nullptr))
    return nullptr;
  PresentationSource::deliver(result, rows.visit, rows.context, rows.out);
  rows.delivered = true;
  return nullptr;
}

static bool recordDialog(SimpleBands& bands, const XpUiScene& scene, const DialogBinding& dialog, bool reader) {
  using Receipt = ListBandPresentation::Receipt;
  if (scene.commands[0].kind != XP_UI_CLEAR) {
    if (!dialog.parent || !captureDialogParent(reader, dialog.parent, bands.underlay, false)) return false;
    bands.frame.useDetachedUnderlay(bands.underlay);
    bands.name = reader ? "Reader percent" : "Floating interval";
  }
  auto* receipt = new (dialog.source.slot) Receipt{};
  receipt->commands = scene.command_count;
  receipt->source = {dialog.source.slot, dialog.source.replay};
  bands.frame.record(*receipt);
  return true;
}

// Rust passes a body only when a delete confirmation leaves the screen.
static const void* retireDialog(void* layout, const char* body, uint8_t selection) {
  const auto* source = renderer.presentationSource();
  if (!source || static_cast<const void*>(source) != layout) return source;
  if (body) {
    const size_t length = strlen(body) + 1;
    if (auto copy = makeUniqueNoThrow<char[]>(length)) {
      memcpy(copy.get(), body, length);
      NavigationList::handoff(
          renderer, new (std::nothrow) DeleteConfirmationOrigin(
                        *static_cast<const ListBandPresentation::Receipt*>(layout), selection, std::move(copy)));
    }
  }
  renderer.forgetPresentation(source);
  return nullptr;
}
