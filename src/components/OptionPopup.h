#pragma once
#include <I18n.h>
#include <xp_option_input.h>

#include <algorithm>
#include <atomic>
#include <functional>
#include <memory>
#include <string>
#include <vector>

#include "GfxRenderer.h"
#include "MappedInputManager.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"

// Modal option picker over the current screen: its texts, input and touch areas.
// Rust paints it (app/epub/option_popup). Touch hit-testing is the SDK's
// InteractionBuffer: each paint registers the option buttons (plus a chrome guard
// rect) on the render task through ReaderOptionAccess, and handleInput routes touch
// snapshots against that table on the loop task, gated by this popup's uiReady
// handshake. A paint builds into InteractionBuffer's non-published generation
// (beginPublishCycle()) and publishes it only once every area is registered, so
// handleInput()'s routePublished()/publishedData() reads on the loop task always see
// a complete table, never one mid-rebuild. uiReady closes when show() replaces the
// popup's data, then stays open across ordinary repaints after the first
// publication so a release cannot be dropped during a highlight repaint.
class OptionPopup {
 public:
  void show(StrId titleId, const StrId* optionIds, int optionCount, int currentIndex,
            std::function<void(int)> onSelect) {
    title = I18N.get(titleId);
    headline.clear();
    ownedStrings.resize(optionCount);
    for (int i = 0; i < optionCount; i++) {
      ownedStrings[i] = I18N.get(optionIds[i]);
    }
    activate(currentIndex, std::move(onSelect));
  }

  void show(const char* titleStr, const char* const* options, int optionCount, int currentIndex,
            std::function<void(int)> onSelect) {
    title = titleStr;
    headline.clear();
    ownedStrings.resize(optionCount);
    for (int i = 0; i < optionCount; i++) {
      ownedStrings[i] = options[i];
    }
    activate(currentIndex, std::move(onSelect));
  }

  // As above, plus a subject line inside the dialog (a book or event title).
  // It wraps to several lines under the caption; the dialog grows to fit.
  void show(const char* titleStr, const char* headlineStr, const char* const* options, int optionCount,
            int currentIndex, std::function<void(int)> onSelect) {
    show(titleStr, options, optionCount, currentIndex, std::move(onSelect));
    headline = headlineStr ? headlineStr : "";
  }

  // Message dialog: a wrapped body under the (optional) title, like the
  // Wi-Fi forget-network prompt. Pass an empty title for a message-only look.
  void showMessage(const char* titleStr, const char* messageStr, const char* const* options, int optionCount,
                   int currentIndex, std::function<void(int)> onSelect) {
    show(titleStr, options, optionCount, currentIndex, std::move(onSelect));
    message = messageStr ? messageStr : "";
  }

  void show(StrId titleId, std::vector<std::string> options, int currentIndex, std::function<void(int)> onSelect) {
    title = I18N.get(titleId);
    headline.clear();
    ownedStrings = std::move(options);
    activate(currentIndex, std::move(onSelect));
  }

  // Borrow each generated label only until it has been copied into the widget.
  template <class LabelSource>
  void show(const char* titleStr, const char* messageStr, int optionCount, int currentIndex, LabelSource writeLabel,
            std::function<void(int)> onSelect) {
    title = titleStr;
    headline.clear();
    ownedStrings.resize(optionCount);
    for (int i = 0; i < optionCount; ++i) writeLabel(i, ownedStrings[i]);
    activate(currentIndex, std::move(onSelect));
    message = messageStr ? messageStr : "";
  }

  bool handleInput(const MappedInputManager& input, const std::function<void()>& requestUpdate,
                   HomeButtonAction home = MappedInputManager::homeButtonAction()) {
    if (!active.load()) return false;

    const freeink::ui::InputSnapshot snap = touchSnapshotFrom(input);
    if (snap.touchPressed || snap.touchReleased || snap.touchHeld) {
      const bool ready = uiReady.load();
      int option = INT32_MIN, pressed = INT32_MIN;
      bool chrome = false;
      if (ready) {
        const auto event = interactions.routePublished(snap);
        if (event && event.action == ACTION_OPTION) option = event.value;
        chrome = event && event.action == ACTION_CHROME;
        if (snap.touchPressed && option == INT32_MIN && !chrome && !(snap.touchReleased && snap.touchX >= 0)) {
          const int16_t idx = interactions.activeIndex();
          if (idx >= 0) {
            const auto& hit = interactions.publishedData()[idx];
            if (hit.action == ACTION_OPTION) pressed = hit.value;
          }
        }
      }
      const auto action =
          xp_option_touch(selectedIndex.load(), ready, snap.touchReleased, snap.touchX >= 0, option, chrome, pressed);
      if (action.highlight || action.confirm) selectedIndex = action.selected;
      if (action.confirm) confirmSelection();
      if (action.dismiss) active = false;
      if (action.confirm || action.dismiss) haptic_feedback::touchAction();
      if (action.highlight || action.confirm || action.dismiss) requestUpdate();
      if (action.consumed) return true;
    }

    const auto swipe = input.wasSwipe();
    if (swipe == MappedInputManager::SwipeDir::Up || swipe == MappedInputManager::SwipeDir::Down) {
      const int rows = visibleOptions.load();
      pendingScroll.fetch_add(swipe == MappedInputManager::SwipeDir::Up ? rows : -rows);
      requestUpdate();
      return true;
    }

    return handleButtons(input.wasPressed(MappedInputManager::Button::NavPrevious, home),
                         input.wasPressed(MappedInputManager::Button::NavNext, home),
                         input.wasReleased(MappedInputManager::Button::Confirm, home),
                         input.wasReleased(MappedInputManager::Button::Back, home), requestUpdate);
  }

  bool handleButtons(const bool previous, const bool next, const bool confirm, const bool back,
                     const std::function<void()>& requestUpdate) {
    if (!active.load()) return false;
    const int count = static_cast<int>(ownedStrings.size());
    const auto action = xp_option_buttons(selectedIndex.load(), count, previous, next, confirm, back);
    if (action.highlight) {
      selectedIndex.store(action.selected);
      pendingScroll = 0;
      followSelection = true;
      requestUpdate();
    } else if (action.confirm) {
      confirmSelection();
      requestUpdate();
    } else if (action.dismiss) {
      active.store(false);
      requestUpdate();
    }
    return action.consumed;
  }

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  int currentSelection() const { return selectedIndex.load(); }
#endif

 private:
  friend struct ReaderOptionAccess;
  size_t optionCount() const { return ownedStrings.size(); }
  const char* caption() const { return title.empty() ? nullptr : title.c_str(); }
  const char* subject() const { return headline.empty() ? nullptr : headline.c_str(); }
  const char* body() const { return message.empty() ? nullptr : message.c_str(); }

 public:
  const char* optionLabel(unsigned i) const { return ownedStrings[i].c_str(); }
  bool isActive() const { return active.load(); }

  // Close without firing the callback (the surface under the popup is going
  // away, e.g. its host screen closes from outside the popup's own input).
  void dismiss() {
    active.store(false);
    onSelectCallback = nullptr;
  }

 private:
  // Bound the visible rows and touch table independently of the option count.
  static constexpr int MAX_OPTIONS = 16;
  static constexpr size_t INTERACTION_CAPACITY = MAX_OPTIONS + 1;
  static constexpr freeink::ui::ActionId ACTION_OPTION = 1;
  static constexpr freeink::ui::ActionId ACTION_CHROME = 2;

  int updateWindow(int selected, int visibleCount, int count) const {
    const bool follow = followSelection.exchange(false);
    const int scroll = pendingScroll.exchange(0);
    firstOption = xp_option_window(firstOption, selected, visibleCount, count, follow, scroll);
    visibleOptions = visibleCount;
    return firstOption;
  }

  void confirmSelection() {
    active = false;
    // A selection can open another popup, for example to display an error.
    auto callback = std::move(onSelectCallback);
    if (callback) callback(selectedIndex.load());
  }

  void activate(int currentIndex, std::function<void(int)> onSelect) {
    const int count = static_cast<int>(ownedStrings.size());
    selectedIndex.store(currentIndex >= 0 && currentIndex < count ? currentIndex : 0);
    firstOption = 0;
    visibleOptions = 1;
    pendingScroll = 0;
    followSelection = true;
    onSelectCallback = std::move(onSelect);
    message.clear();
    uiReady = false;
    active.store(count > 0);
  }

  std::atomic<bool> active{false};
  std::string title;
  std::string headline;
  std::string message;
  std::vector<std::string> ownedStrings;
  std::atomic<int> selectedIndex{0};
  // Only rendering moves the viewport; input queues scroll/follow requests.
  mutable int firstOption = 0;
  mutable std::atomic<int> visibleOptions{1};
  mutable std::atomic<int> pendingScroll{0};
  mutable std::atomic<bool> followSelection{true};
  std::function<void(int)> onSelectCallback;
  // Written by the render task (frame registration), routed by the loop task;
  // uiReady gates routing until the current popup data has been published.
  mutable freeink::ui::InteractionBuffer<INTERACTION_CAPACITY> interactions;
  mutable std::atomic<bool> uiReady{false};
#if FREEINK_UC8253_RESIDENT_ONLY
  int16_t paintedSelection = 0;
  uint8_t paintedOrientation = 0;
#endif
};
