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
      // Interactions are registered on the render task; only route once the
      // first render after show() has populated the table (uiReady handshake).
      if (uiReady) {
        const freeink::ui::ActionEvent event = interactions.routePublished(snap);
        if (event && event.action == ACTION_OPTION) {
          // Tap released on an option: select it, fire, dismiss.
          selectedIndex = event.value;
          confirmSelection();
          haptic_feedback::touchAction();
          requestUpdate();
          return true;
        }
        if (event && event.action == ACTION_CHROME) {
          // Taps on the dialog chrome (title, padding) keep the popup open.
          return true;
        }
        if (snap.touchReleased && snap.touchX >= 0) {
          // Tap released outside the dialog: dismiss without firing. Swipe-end
          // releases arrive with -1,-1 coords and fall through (no dismiss).
          active = false;
          haptic_feedback::touchAction();
          requestUpdate();
          return true;
        }
        if (snap.touchPressed) {
          // Touch-down on an option moves the highlight (route() latched the
          // hit as the active interaction; read it back, no re-hit-testing).
          const int16_t idx = interactions.activeIndex();
          if (idx >= 0) {
            const freeink::ui::Interaction& hit = interactions.publishedData()[idx];
            if (hit.action == ACTION_OPTION && selectedIndex != hit.value) {
              selectedIndex = hit.value;
              requestUpdate();
            }
          }
        }
      }
      if (!snap.touchReleased || snap.touchX >= 0) return true;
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
    if (previous) {
      selectedIndex.store((selectedIndex.load() - 1 + count) % count);
      pendingScroll = 0;
      followSelection = true;
      requestUpdate();
      return true;
    } else if (next) {
      selectedIndex.store((selectedIndex.load() + 1) % count);
      pendingScroll = 0;
      followSelection = true;
      requestUpdate();
      return true;
    } else if (confirm) {
      confirmSelection();
      requestUpdate();
      return true;
    } else if (back) {
      active.store(false);
      requestUpdate();
      return true;
    }
    return true;
  }

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  int currentSelection() const { return selectedIndex.load(); }
#endif

 public:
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

 public:
  // Bound the visible rows and touch table independently of the option count.
  static constexpr int MAX_OPTIONS = 16;
  static constexpr size_t INTERACTION_CAPACITY = MAX_OPTIONS + 1;
  static constexpr freeink::ui::ActionId ACTION_OPTION = 1;
  static constexpr freeink::ui::ActionId ACTION_CHROME = 2;

  int updateWindow(int selected, int visibleCount, int count) const {
    if (followSelection.exchange(false)) {
      firstOption = freeink::ui::listTopIndexFor(selected, firstOption, visibleCount, count);
    }
    const int scroll = std::clamp(pendingScroll.exchange(0), -count, count);
    firstOption = std::clamp(firstOption + scroll, 0, count - visibleCount);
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
XpAppText text(const std::string& value) { return {reinterpret_cast<const uint8_t*>(value.data()), value.size()}; }
XpAppText text(const char* value) { return {reinterpret_cast<const uint8_t*>(value), strlen(value)}; }
// C-string consumers borrow terminated owner storage; spans use owned() or view().
const char* pathText(XpAppText value) {
  if (!value.len) return "";
  assert(value.data && value.data[value.len] == 0);
  return reinterpret_cast<const char*>(value.data);
}

struct ReaderOptionAccess {
  struct Source {
    const OptionPopup* live;
    const void* saved;  // Rust reads its own copy (option_popup/saved.rs).
    int16_t selection;  // Negative values follow the live widget.
    bool title;         // Otherwise the body is a centered message.
  };
  int32_t (*begin)(const Source*, int16_t, XpAppText*, XpUiRect*);
  int32_t (*window)(const Source*, XpUiRect, int32_t, int32_t*);
  XpAppText (*row)(const Source*, XpUiRect, int32_t, bool, uint8_t*);
  void (*publish)(const OptionPopup*);

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  const PresentationSource* (*source)();
  uint32_t (*unprepared)(const OptionPopup*, int32_t*);
  const char* (*label)(const void*, uint32_t);
  int32_t (*selection)(const OptionPopup*);
  int32_t uiFont;
  // Rust fills the request and visits the rows itself (option_popup/rows.rs).
#if FREEINK_UC8253_RESIDENT_ONLY
  // Rust reads the flag of a native receiver (render/actions.rs, allows_changed_source).
  void (*commit)(OptionPopup*, int32_t, uint8_t, PresentationSource::Replay);
  int32_t (*painted)(const OptionPopup*, uint8_t*);
  int32_t (*visible)(const OptionPopup*, int32_t*);
#endif

  static uint32_t pending(const OptionPopup* popup, int32_t* font) {
    if (popup->uiReady) return 0;
    *font = uiScaleSpec().bodyFontId;
    return 2 + popup->optionCount();
  }
  static const char* borrow(const void* raw, uint32_t index) {
    const auto& popup = *static_cast<const OptionPopup*>(raw);
    if (index == UINT32_MAX) return popup.caption();
    if (index == 0) return popup.subject();
    if (index == 1) return popup.body();
    return popup.optionLabel(index - 2);
  }
#if FREEINK_UC8253_RESIDENT_ONLY
  static void remember(OptionPopup* popup, int32_t selection, uint8_t orientation, PresentationSource::Replay replay) {
    popup->paintedSelection = selection;
    popup->paintedOrientation = orientation;
    renderer.publishPresentation(popup, replay);
  }
  static int32_t read(const OptionPopup* popup, uint8_t* orientation) {
    *orientation = popup->paintedOrientation;
    return popup->paintedSelection;
  }
  static int32_t viewport(const OptionPopup* popup, int32_t* first) {
    *first = popup->firstOption;
    return popup->optionCount();
  }
#endif
#endif

  static int32_t start(const Source* source, int16_t line, XpAppText* title, XpUiRect* bounds) {
    const auto* popup = source->live;
    if (source->selection < 0 && !popup->isActive()) return 0;
    refreshSharedUiThemeTokens(line);
    const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
    *bounds = {int16_t(safe.x), int16_t(safe.y), int16_t(safe.width), int16_t(safe.height)};
#if FREEINK_UC8253_RESIDENT_ONLY
    if (source->saved) return 0;
#endif
    *title = text(source->title ? popup->title : popup->message);
    popup->interactions.beginPublishCycle();
    popup->interactions.clear();
    return popup->optionCount();
  }

  static int32_t current(const OptionPopup* popup) { return popup->selectedIndex.load(); }

  static int32_t open(const Source* source, XpUiRect rect, int32_t visible, int32_t* selected) {
    namespace fui = freeink::ui;
    const auto* popup = source->live;
    const int first = selected ? popup->updateWindow(*selected, visible, popup->optionCount()) : popup->firstOption;
    popup->interactions.addInteraction(
        {{rect.x, rect.y, rect.w, rect.h}, OptionPopup::ACTION_CHROME, 0, fui::InputTouch, fui::StateNormal, 0});
    return first;
  }

  static XpAppText hit(const Source* source, XpUiRect rect, int32_t index, bool selected, uint8_t* state) {
    namespace fui = freeink::ui;
    const auto* popup = source->live;
    const fui::Rect screen{0, 0, int16_t(renderer.getScreenWidth()), int16_t(renderer.getScreenHeight())};
    const auto hit =
        fui::ensureMinTouchRect({rect.x, rect.y, rect.w, rect.h}, fui::DeviceContext{}.minTouchSize, screen);
    const auto base = selected ? fui::StateFocused : fui::StateNormal;
    popup->interactions.addInteraction({hit, OptionPopup::ACTION_OPTION, int16_t(index), fui::InputTouch, base, 0});
    const auto flags = popup->interactions.stateFor(OptionPopup::ACTION_OPTION, index, base);
    *state = fui::hasState(flags, fui::StateActive) ? 2 : fui::hasState(flags, fui::StateFocused) ? 1 : 0;
    return text(popup->ownedStrings[index]);
  }

  static void finish(const OptionPopup* popup) {
    popup->interactions.publish();
    popup->uiReady = true;
  }
};
extern "C" int32_t xp_reader_popup_index(const OptionPopup* popup) { return ReaderOptionAccess::current(popup); }
extern "C" const ReaderOptionAccess XP_EPUB_OPTIONS{
    ReaderOptionAccess::start,
    ReaderOptionAccess::open,
    ReaderOptionAccess::hit,
    ReaderOptionAccess::finish,
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    [] { return renderer.presentationSource(); },
    ReaderOptionAccess::pending,
    ReaderOptionAccess::borrow,
    [](const OptionPopup* p) -> int32_t { return p->currentSelection(); },
    UI_12_FONT_ID,
#if FREEINK_UC8253_RESIDENT_ONLY
    ReaderOptionAccess::remember,
    ReaderOptionAccess::read,
    ReaderOptionAccess::viewport,
#endif
#endif
};
extern "C" bool xp_selection_buttons(OptionPopup* popup, uint8_t buttons) {
  bool changed = false;
  popup->handleButtons(buttons & Input::INPUT_PREVIOUS, buttons & Input::INPUT_NEXT, buttons & Input::INPUT_CONFIRM,
                       buttons & Input::INPUT_BACK, [&] { changed = true; });
  return changed;
}
extern "C" void xp_selection_error(OptionPopup* popup, const char* title, const char* back, bool* confirmed) {
  popup->show(title, &back, 1, 0, [confirmed](int) { *confirmed = true; });
}

XpUiSelectionLayout selectionLayoutFacts(const GfxRenderer& renderer, const MappedInputManager& mappedInput) {
  const auto& m = UITheme::getInstance().getMetrics();
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  const int font = uiScaleSpec().smallFontId;
  return {{0, 0, static_cast<int16_t>(renderer.getScreenWidth()), static_cast<int16_t>(renderer.getScreenHeight())},
          {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
           static_cast<int16_t>(safe.height)},
          static_cast<int16_t>(top),
          static_cast<int16_t>(right),
          static_cast<int16_t>(bottom),
          static_cast<int16_t>(left),
          static_cast<int16_t>(m.verticalSpacing),
          static_cast<int16_t>(m.menuSpacing),
          static_cast<int16_t>(m.topPadding),
          0,
          0,
          0,
          font,
          static_cast<uint8_t>(mappedInput.hasTouch()),
          static_cast<uint8_t>(m.controlRadius),
          0,
          0};
}
void sampleKoLayout(GfxRenderer& renderer, MappedInputManager& mappedInput, XpKoLayout& layout, int body, bool sync) {
  const auto& m = UITheme::getInstance().getMetrics();
  const auto& tokens = refreshSharedUiThemeTokens(body);
  int top = 0, right = 0, bottom = 0, left = 0;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  const auto header = sync ? UITheme::getInstance().getHeaderRect(renderer, true, false)
                           : Rect{0, m.topPadding, renderer.getScreenWidth(), m.headerHeight};
  const auto fonts = uiScaleSpec();
  auto& style = layout.list;
  style.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                  static_cast<int16_t>(renderer.getScreenHeight())};
  style.area = {static_cast<int16_t>(left), static_cast<int16_t>(top),
                static_cast<int16_t>(style.screen.w - left - right),
                static_cast<int16_t>(style.screen.h - top - bottom)};
  style.font = fonts.bodyFontId;
  style.min_touch = std::max(freeink::ui::DeviceContext{}.minTouchSize, tokens.minTouchSize);
  style.row_height = mappedInput.hasTouch() ? tokens.rowHeight : m.listRowHeight;
  style.row_gap = tokens.listRowGap;
  style.inset = tokens.listInset;
  style.padding = tokens.listSidePadding;
  style.radius = tokens.listRowRadius;
  style.selection = static_cast<uint8_t>(tokens.listSelectionStyle);
  style.bold = tokens.bodyText.bold;
  layout.safe = {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
                 static_cast<int16_t>(safe.height)};
  layout.header = {static_cast<int16_t>(header.x), static_cast<int16_t>(header.y), static_cast<int16_t>(header.width),
                   static_cast<int16_t>(header.height)};
  layout.small_font = fonts.smallFontId;
  layout.fixed_font = UI_10_FONT_ID;
  layout.header_bottom = m.topPadding + m.headerHeight;
  layout.hints_height = m.buttonHintsHeight;
  layout.spacing = m.verticalSpacing;
  layout.space_xs = tokens.spaceXs;
  layout.space_sm = tokens.spaceSm;
  layout.space_md = tokens.spaceMd;
  layout.space_lg = tokens.spaceLg;
  layout.touch = mappedInput.hasTouch();
}

const auto koLayout = [](XpKoLayout* out, int body, bool sync) {
          if (out)
            sampleKoLayout(renderer, mappedInputManager, *out, body, sync);
          else
            refreshSharedUiThemeTokens(body);
        };
struct BootMetrics {
  // cppcheck-suppress unusedStructMember // Read by Rust through xp_boot_metrics in app/startup.rs:46-60.
  int16_t width, height, side, top, header, spacing;
};
extern "C" BootMetrics xp_boot_metrics() {
  const auto& m = UITheme::getInstance().getMetrics();
  return {static_cast<int16_t>(renderer.getScreenWidth()),
          static_cast<int16_t>(renderer.getScreenHeight()),
          static_cast<int16_t>(m.contentSidePadding),
          static_cast<int16_t>(m.topPadding),
          static_cast<int16_t>(m.headerHeight),
          static_cast<int16_t>(m.verticalSpacing)};
}


struct StatusLayout {
  int16_t width, bottomEdge, top, bar;
  uint8_t mode, title;
};
void status(StatusLayout* layout) {
  const auto sb = SETTINGS.statusBarSpec();
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  *layout = {int16_t(renderer.getScreenWidth()),
             int16_t(renderer.getScreenHeight() - bottom),
             int16_t(top),
             int16_t(UITheme::getInstance().getStatusBarHeight()),
             sb.xtcMode,
             sb.titleMode};
}
void chapters(XpUiXtcLayout* out, const char** hints) {
  if (hints) {
    const auto labels = mappedInputManager.mapLabels(hints[0], hints[1], hints[2], hints[3]);
    hints[0] = labels.btn1;
    hints[1] = labels.btn2;
    hints[2] = labels.btn3;
    hints[3] = labels.btn4;
    return;
  }
  const auto& metrics = UITheme::getInstance().getMetrics();
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  const auto scale = uiScaleSpec();
  const bool touch = BoardConfig::hasTouch();
  auto& layout = *out;
  layout = {};
  layout.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                   static_cast<int16_t>(renderer.getScreenHeight())};
  layout.safe = {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
                 static_cast<int16_t>(safe.height)};
  layout.list.font = scale.bodyFontId;
  layout.list.row_height = metrics.listRowHeight;
  layout.list.row_gap = metrics.listRowGap;
  layout.list.inset = metrics.listInset;
  layout.list.padding = metrics.listSidePadding;
  layout.list.scroll_width = metrics.listScrollWidth;
  layout.list.radius = metrics.listRowRadius;
  layout.list.selection = metrics.listSelectionStyle;
  layout.list.scroll_left = metrics.listScrollSide;
  layout.list.bold = metrics.listTitleBold;
  layout.title_font = UI_12_FONT_ID;
  layout.hint_font = SETTINGS.uiTheme == CrossPointSettings::CLASSIC ? UI_10_FONT_ID : SMALL_FONT_ID;
  layout.top_padding = metrics.topPadding;
  layout.header_height = metrics.headerHeight;
  layout.spacing = metrics.verticalSpacing;
  switch (static_cast<CrossPointSettings::UI_THEME>(SETTINGS.uiTheme)) {
    case CrossPointSettings::CLASSIC:
      layout.footer_style = 0;
      break;
    case CrossPointSettings::ROUNDEDRAFF:
      layout.footer_style = 2;
      break;
    case CrossPointSettings::LYRA:
    case CrossPointSettings::LYRA_3_COVERS:
    case CrossPointSettings::COVER_GRID:
      layout.footer_style = 1;
      break;
  }
  layout.touch = touch;
}
const auto selection_layout = [](XpUiSelectionLayout* out) { *out = selectionLayoutFacts(*target, *mapped); };
const auto popup_open = []() -> void* { return makeUniqueNoThrow<OptionPopup>().release(); };
const auto popup_close = [](void* handle) {
#if FREEINK_UC8253_RESIDENT_ONLY && !defined(XP_APP_TEST)
            target->forgetDirectPresentation(handle);
#endif
            delete static_cast<OptionPopup*>(handle);
          };
const auto popup_active = [](void* handle) -> uint8_t { return static_cast<OptionPopup*>(handle)->isActive(); };
const auto popup_show = [](void* handle, XpAppText title, XpAppText message, uint32_t count, int32_t selected,
             uint8_t (*label)(void*, uint32_t, XpAppTextSink, void*), void* labelContext,
             void (*choose)(void*, int32_t), void* choiceContext) {
            assert(count <= INT32_MAX);
            static_cast<OptionPopup*>(handle)->show(
                pathText(title), pathText(message), static_cast<int>(count), selected,
                [label, labelContext](int index, std::string& output) {
                  const auto copy = [](void* context, XpAppText value) -> uint8_t {
                    auto& destination = *static_cast<std::string*>(context);
                    if (value.len)
                      destination.assign(reinterpret_cast<const char*>(value.data), value.len);
                    else
                      destination.clear();
                    return 1;
                  };
                  if (!label(labelContext, index, copy, &output)) output.clear();
                },
                [choose, choiceContext](int index) { choose(choiceContext, index); });
          };
const auto popup_dismiss = [](void* handle) { static_cast<OptionPopup*>(handle)->dismiss(); };
const auto popup_input = [](void* handle, uint8_t home, XpEpubPopupInput* out) {
            auto& popup = *static_cast<OptionPopup*>(handle);
            *out = {};
            out->consumed = popup.handleInput(*mapped, [&] { out->changed = 1; }, static_cast<HomeButtonAction>(home));
            out->active = popup.isActive();
          };
const auto createFilePopup = [](OptionPopup* widget) { new (widget) OptionPopup; };
const auto destroyFilePopup = [](OptionPopup* widget) { std::destroy_at(widget); };
const auto showFilePopup = [](OptionPopup* widget, const char* subject, const char* const* options, int count, int* selected) {
      widget->show("", subject, options, count, 0, [selected](int i) { *selected = i; });
    };
const auto filesLayout = [](XpUiFileLayout* layout, bool* icons, bool* extensions) {
      const auto area = UITheme::getContentArea(renderer);
      layout->theme.safe = {int16_t(area.x), int16_t(area.y), int16_t(area.width), int16_t(area.height)};
      layout->theme.help_font = SMALL_FONT_ID;
      const auto& metrics = UITheme::getInstance().getMetrics();
      layout->hints_height = metrics.buttonHintsHeight;
      layout->side_padding = metrics.contentSidePadding;
      *icons = GUI.showsFileIcons();
      *extensions = SETTINGS.showFileExtensions;
    };
const auto fileLabels = [](const char** labels) {
      const auto mapped = mappedInputManager.mapLabels(labels[0], labels[1], labels[2], labels[3]);
      labels[0] = mapped.btn1;
      labels[1] = mapped.btn2;
      labels[2] = mapped.btn3;
      labels[3] = mapped.btn4;
    };
const auto showLibraryPopup = [](OptionPopup* popup, const char* title, const char* subject, const char* const* options, int count,
       int* selected) {
      popup->show(title, subject, options, count, 0, [selected](int choice) { *selected = choice; });
    };
const char* xp_settings_option(void* popup, unsigned i) { return static_cast<OptionPopup*>(popup)->optionLabel(i); }
namespace textsettings {
struct PreviewLayout {
  std::unique_ptr<uint8_t[]> arena;
  size_t size = 0;
  std::span<const uint8_t> sourceBytes() const { return {arena.get(), size}; }
  XpUiTextPreviewKey key{};
};
enum class Operation : uint8_t { Construct, Release, Layout = 3, Paint, VectorFont };
struct TextStorage {
  OptionPopup popup;
  PreviewLayout preview;
};
void storage(GfxRenderer& renderer, MappedInputManager& input, uint8_t operation, void* raw, void* data) {
  auto* slot = static_cast<TextStorage*>(raw);
  switch (static_cast<Operation>(operation)) {
    case Operation::Construct:
      ::new (slot) TextStorage{};
      *static_cast<void**>(data) = &slot->popup;
      return;
    case Operation::Release:
      std::destroy_at(slot);
      return;

    default: std::abort();
  }
}
}
