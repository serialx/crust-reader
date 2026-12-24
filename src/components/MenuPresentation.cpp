#include "MenuPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <I18n.h>
#include <Memory.h>
#include <xp_ui_reader_chrome.h>

#include "NavigationList.h"
#include "SleepListSource.h"
#include "activities/network/NetworkModeSelectionActivity.h"
#include "fontIds.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

namespace {
struct MenuRows {
  NetworkModeSelectionActivity* network;
  const char* labels[6];
  XpUiCommand* cut;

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

static_assert(sizeof(MenuRows) == 32 && offsetof(MenuRows, cut) == 28);
static_assert(sizeof(ListBandPresentation::Receipt) == 52 && offsetof(ListBandPresentation::Receipt, source) == 0);

MenuRows* menuRows(void* slot) {
  return reinterpret_cast<MenuRows*>(static_cast<uint8_t*>(slot) + sizeof(ListBandPresentation::Receipt));
}

// Rebuild the outgoing selector after its Rust owner and command storage have been released.
extern "C" uint16_t xp_join_network_commands(XpUiCommand*, const XpUiListState*, const XpUiSettingsLayout*,
                                             const XpNetworkModeRows*);

class JoinNetworkOrigin final : public NavigationList {
  const XpUiListState state;

 public:
  JoinNetworkOrigin(GfxRenderer& renderer, const ListBandPresentation::Receipt& receipt, const XpUiListState& state)
      : NavigationList(KIND, renderer, receipt), state(state) {}

 private:
  static bool rebuild(NavigationList& kept, DetachedRows& out) {
    auto& self = static_cast<JoinNetworkOrigin&>(kept);
    auto activity = makeUniqueNoThrow<NetworkModeSelectionActivity>(self.renderer, mappedInputManager);
    auto commands = makeUniqueNoThrow<XpUiCommand[]>(24);
    if (!activity || !commands) return false;
    XpUiSettingsLayout layout{};
    activity->physicalLayout(layout);
    const auto visible = activity->visibleRows();
    const auto used = xp_join_network_commands(commands.get(), &self.state, &layout, &visible);
    if (!used) return false;
    const XpUiScene scene{commands.get(), nullptr, nullptr, 1, used, 0, 0, XP_UI_NONE, 0};
    MenuRows rows{activity.get(), {}, nullptr};
    return self.freeze(scene, rows.bindings(), MenuRows::freeze, out);
  }
  static constexpr Kind KIND = kindOf<JoinNetworkOrigin>(rebuild);
};
}  // namespace

void* recordMenu(ListBandPresentation& frame, const XpUiScene& scene, void* slot, PresentationSource::Replay replay) {
  auto* receipt = ::new (slot) ListBandPresentation::Receipt{};
  receipt->source = {slot, replay};
  receipt->commands = scene.command_count;
  frame.record(*receipt);
  auto* rows = menuRows(slot);
  // A language change selects a different immutable translation address.
  if (rows->cut && renderer.isSdCardFont(UI_12_FONT_ID)) {
    if (rows->cut->resource != reinterpret_cast<uintptr_t>(tr(STR_SETTINGS_TITLE))) *rows->cut = {};
    frame.homeTitle = rows->cut;
  }
  return rows;
}

bool freezeNetworkModeRow(void* rows, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
  return MenuRows::freeze(rows, frame, c, clip);
}

bool deliverMenu(void* slot, const XpUiScene& scene, void* operands, PresentationSource::Use visit, void* context,
                 DetachedRows* out, bool repeat) {
  const auto& receipt = *static_cast<ListBandPresentation::Receipt*>(slot);
  if (scene.command_count != receipt.commands) return false;
  auto& rows = *static_cast<MenuRows*>(operands);
  if (repeat)
    return captureSleepList(renderer, scene.commands, scene.command_count, receipt, &rows, MenuRows::describe, *out);
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
  if (!frame) return false;
  UiPlanMetrics metrics(rows.network ? renderer.getFontMap().raw() : nullptr);
  metrics.measureSpace(UI_10_FONT_ID);
  frame->replay(receipt);
  return frame->prepare(rows.bindings(), MenuRows::freeze, true) && frame->reproducesOriginal() &&
         ListBandPresentation::deliver(std::move(frame), visit, context, out);
}

extern "C" void xp_native_join_network_handoff(const XpUiCommand* commands, size_t count, const XpUiListState* state,
                                               PresentationSource::Replay expected) {
  const auto* source = renderer.presentationSource();
  if (!source || source->replay != expected || source->owner != source || !commands) return;
  const auto& receipt = *static_cast<const ListBandPresentation::Receipt*>(source->owner);
  // Only the departing selector's own command tail may supply its origin.
  if (receipt.commands > count || static_cast<const void*>(commands + receipt.commands) != source ||
      !menuRows(source->owner)->network)
    return;
  NavigationList::handoff(renderer, new (std::nothrow) JoinNetworkOrigin(renderer, receipt, *state));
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
