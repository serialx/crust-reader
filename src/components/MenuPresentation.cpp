#include "MenuPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <I18n.h>
#include <Memory.h>
#include <xp_ui_reader_chrome.h>

#include "NavigationList.h"
#include "SleepListSource.h"
#include "activities/OwnedLegacyActivity.h"
#include "activities/network/NetworkModeSelectionActivity.h"
#include "fontIds.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

namespace {
struct SettingsCommandTail {
  XpUiCommand* spare;
  size_t count;
  const char* labels[6];
};

struct NetworkCommandTail {
  XpUiCommand* spare;
  size_t count;
  void* object;
};

struct MenuRows {
  NetworkModeSelectionActivity* network;
  const char* labels[6];

  static bool describe(void* p, const XpUiCommand& command, SleepListLeaf& leaf) {
    auto& root = *static_cast<MenuRows*>(p);
    const auto handle = command.resource;
    if (handle == (root.network ? XP_UI_NETWORK_HEADER : 0x80000001u)) {
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.labels[0] = root.network ? tr(STR_FILE_TRANSFER) : tr(STR_SETTINGS_TITLE);
      leaf.labels[1] = root.network ? nullptr : CROSSPOINT_VERSION;
      leaf.custom = [](GfxRenderer&, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                       const SleepListLeaf& header) {
        return frame.screenHeader(c, clip, header.labels[0], header.labels[1], true);
      };
      return true;
    }
    if (handle == (root.network ? XP_UI_NETWORK_FOOTER : 0x80000002u)) {
      leaf.kind = SleepListLeaf::Kind::Footer;
      const auto labels = mappedInputManager.mapLabels(tr(STR_BACK), tr(STR_SELECT), tr(STR_DIR_UP), tr(STR_DIR_DOWN));
      leaf.labels[0] = labels.btn1;
      leaf.labels[1] = labels.btn2;
      leaf.labels[2] = labels.btn3;
      leaf.labels[3] = labels.btn4;
      return true;
    }
    if (root.network) return root.network->describeSleepRow(command, leaf);
    if (handle == 0 || handle > 24) return false;
    const unsigned row = (handle - 1) / 4;
    if ((handle - 1) % 4 == 0) {
      leaf.labels[0] = root.labels[row];
      return true;
    }
    if (handle % 4 != 0) return false;
    // Reuse the scene clip as in the live plan, without allocating a clip for every icon.
    leaf.kind = SleepListLeaf::Kind::SceneClippedIcon;
    leaf.icon = {XP_READER_ICONS.settings32[row], 32, 32, freeink::ui::BitmapFormat::Mask1};
    return true;
  }

  static bool freeze(void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    SleepListLeaf leaf;
    return describe(p, c, leaf) && freezeListLeaf(renderer, frame, c, clip, leaf);
  }
  XpUiPaint bindings() {
    return {this, nullptr, nullptr, [](void*, uint32_t h, uint32_t gen) -> uint8_t { return gen == 1 && h != 0; },
            nullptr};
  }
};

struct MenuPresentation {
  ListBandPresentation::Receipt receipt;
  const XpUiCommand* commands;
  MenuRows rows;
  static bool replay(void* p, PresentationSource::Use use, void* context, DetachedRows* detached, bool repeat) {
    auto& root = *static_cast<MenuPresentation*>(p);
    if (detached && repeat &&
        captureSleepList(renderer, root.commands, root.receipt.commands, root.receipt, &root.rows, MenuRows::describe,
                         *detached))
      return true;
    const XpUiScene scene{root.commands, nullptr, nullptr, 1, root.receipt.commands, 0, 0, XP_UI_NONE, 0};
    auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
    if (!frame) return false;
    UiPlanMetrics metrics(root.rows.network ? renderer.getFontMap().raw() : nullptr);
    metrics.measureSpace(UI_10_FONT_ID);
    frame->replay(root.receipt);
    return frame->prepare(root.rows.bindings(), MenuRows::freeze, true) && frame->reproducesOriginal() &&
           ListBandPresentation::deliver(std::move(frame), use, context, detached);
  }
  static MenuPresentation* record(ListBandPresentation& frame, const XpUiScene& scene, XpUiCommand* spare,
                                  size_t count) {
    static_assert(alignof(MenuPresentation) <= alignof(XpUiCommand));
    if (count * sizeof(XpUiCommand) < sizeof(MenuPresentation)) return nullptr;
    auto* menu = ::new (spare) MenuPresentation{};
    menu->commands = scene.commands;
    menu->receipt.commands = scene.command_count;
    menu->receipt.source = {menu, replay};
    frame.record(menu->receipt);
    return menu;
  }
};
// Rebuild the outgoing selector after its Rust owner and command storage have been released.
extern "C" uint16_t xp_join_network_commands(XpUiCommand*, const XpUiListState*, const XpUiSettingsLayout*,
                                             const XpNetworkModeRows*);

class JoinNetworkOrigin final : public NavigationList {
  const XpUiListState state;

 public:
  JoinNetworkOrigin(GfxRenderer& renderer, const ListBandPresentation::Receipt& receipt, const XpUiListState& state)
      : NavigationList(renderer, receipt), state(state) {}

 private:
  bool rebuild(DetachedRows& out) override {
    auto activity = makeUniqueNoThrow<NetworkModeSelectionActivity>(renderer, mappedInputManager);
    auto commands = makeUniqueNoThrow<XpUiCommand[]>(24);
    if (!activity || !commands) return false;
    XpUiSettingsLayout layout{};
    activity->physicalLayout(layout);
    const auto visible = activity->visibleRows();
    const auto used = xp_join_network_commands(commands.get(), &state, &layout, &visible);
    if (!used) return false;
    const XpUiScene scene{commands.get(), nullptr, nullptr, 1, used, 0, 0, XP_UI_NONE, 0};
    MenuRows rows{activity.get(), {}};
    return freeze(scene, rows.bindings(), MenuRows::freeze, out);
  }
};
}  // namespace

void recordSettingsRoot(ListBandPresentation& frame, const XpUiScene& scene, void* operands) {
  const auto& storage = *static_cast<SettingsCommandTail*>(operands);
  if (auto* menu = MenuPresentation::record(frame, scene, storage.spare, storage.count)) {
    std::copy_n(storage.labels, 6, menu->rows.labels);
    // The translation table is immutable. A language change selects another address.
    if (storage.count * sizeof(XpUiCommand) >= sizeof(MenuPresentation) + sizeof(XpUiCommand) &&
        renderer.isSdCardFont(UI_12_FONT_ID)) {
      auto& cut = storage.spare[storage.count - 1];
      if (cut.resource != reinterpret_cast<uintptr_t>(tr(STR_SETTINGS_TITLE))) cut = {};
      frame.homeTitle = &cut;
    }
  }
}

bool freezeNetworkModeRow(void* rows, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
  return MenuRows::freeze(rows, frame, c, clip);
}

void* recordNetworkModes(ListBandPresentation& frame, const XpUiScene& scene, void* operands) {
  const auto& storage = *static_cast<NetworkCommandTail*>(operands);
  if (auto* menu = MenuPresentation::record(frame, scene, storage.spare, storage.count)) {
    menu->rows.network = static_cast<NetworkModeSelectionActivity*>(nativeActivity(storage.object));
    return &menu->rows;
  }
  return nullptr;
}

extern "C" void xp_native_join_network_handoff(const XpUiCommand* commands, size_t count, const XpUiListState* state) {
  const auto* source = renderer.presentationSource();
  if (!source || source->replay != MenuPresentation::replay) return;
  const auto& menu = *static_cast<const MenuPresentation*>(source->owner);
  if (!menu.rows.network || menu.commands != commands || menu.receipt.commands > count) return;
  NavigationList::handoff(renderer, new (std::nothrow) JoinNetworkOrigin(renderer, menu.receipt, *state));
}

extern "C" void xp_native_menu_forget(const XpUiCommand* commands, size_t count) {
  const auto* source = renderer.presentationSource();
  const auto address = reinterpret_cast<uintptr_t>(source);
  const auto base = reinterpret_cast<uintptr_t>(commands);
  if (source && commands && address >= base && address - base < count * sizeof(*commands)) {
    renderer.forgetPresentation(source);
  }
}
#endif
