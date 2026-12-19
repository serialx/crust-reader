#ifndef CROSSPOINT_UI_ORACLE
#error "UiOracleEntry.cpp is only for the local ui_oracle environment"
#endif

#include <HalStorage.h>
#include <Logging.h>
#include <Memory.h>

#include "FixtureSelector.h"
#include "UiOracleFrontlight.h"
#include "UiOracleKOReader.h"
#include "activities/ActivityManager.h"
#include "activities/settings/HomeButtonSettingsActivity.h"
#include "activities/util/DetailsActivity.h"

extern "C" bool xp_app_push_frontlight();
// rust/crates/xp-ffi/src/app/catalog/opds/oracle.rs: stages one OPDS browser
// fixture (1 browse, 2 empty, 3 auth, 4 error, 5 loading, 6 download, 7 bytes).
extern "C" bool xp_opds_oracle_launch(uint8_t fixture);
// rust/crates/xp-ffi/src/app/catalog/plugins/binding/screen/oracle.rs: stages
// one plugin catalog fixture (1 browse, 2 XML, 3 lists, 4 empty, 5 error,
// 6 loading, 7 Wi-Fi, 8 search, 9 download, 10 done, 11 no token, 12 auth).
extern "C" bool xp_plugin_oracle_launch(uint8_t fixture);
// rust/crates/xp-ffi/src/app/catalog/hub.rs: stages one Plugin Hub fixture
// (1 download, 2 done, 3 error, 4 loading).
extern "C" bool xp_app_oracle_hub(uint8_t fixture);

UiOracleFrontlight uiOracleFrontlight;
#ifdef CROSSPOINT_UPDATE_UI_ORACLE
bool uiUpdateOracleEnter(GfxRenderer&, MappedInputManager&, std::string_view);
#endif

namespace {
UiOracleCase wifiCase = UiOracleCase::Invalid;
constexpr char SELECTOR_PATH[] = "/.crosspoint/ui-oracle-case.txt";

void openDetails(GfxRenderer& renderer, MappedInputManager& input, const UiOracleCase selected) {
  // Static storage keeps DetailsSpec's string objects off the small loop stack.
  static DetailsSpec spec;
  spec.header = "Fixture catalog";
  spec.title = "The Observatory";
  spec.author = "Synthetic Author";
  spec.source = "Local fixture";
  spec.metadata = "Edition 1 | English";
  spec.status = "Available";
  spec.copies = "2 copies";
  spec.holds = "No holds";
  spec.descriptionHeading = "Description";
  spec.descriptionHtml = selected == UiOracleCase::DetailsHtml;
  spec.description = spec.descriptionHtml
                         ? "<h2>A clear night</h2><p>A <b>synthetic</b> description with <i>styled text</i>.</p>"
                           "<p>Explore the observatory and its library.</p>"
                         : "A synthetic description of an observatory and its library. "
                           "Every title and author in this fixture is public test data.";
  spec.showCover = selected != UiOracleCase::DetailsPlain;
  spec.coverPath = selected == UiOracleCase::DetailsCover ? "/OracleCover.png" : "";
  spec.actionLabel = "Read fixture";
  auto activity = makeUniqueNoThrow<DetailsActivity>(renderer, input, std::move(spec));
  if (!activity) {
    LOG_ERR("ORACLE", "OOM: Details activity (%u bytes)", static_cast<unsigned>(sizeof(DetailsActivity)));
    return;
  }
  activityManager.replaceActivity(std::move(activity));
}
}  // namespace

int32_t uiOracleWifiConnectionStatus(const int32_t actual) { return wifiCase == UiOracleCase::WifiSave ? 3 : actual; }

void uiOracleEnter(GfxRenderer& renderer, MappedInputManager& input) {
  if (!Storage.exists(SELECTOR_PATH)) return;
  HalFile file;
  if (!Storage.openFileForRead("ORACLE", SELECTOR_PATH, file)) return;
  const size_t size = file.size();
  if (size == 0 || size > UI_ORACLE_SELECTOR_MAX) {
    LOG_ERR("ORACLE", "Rejected selector length");
    return;
  }
  char selector[UI_ORACLE_SELECTOR_MAX];
  if (file.read(selector, size) != static_cast<int>(size)) {
    LOG_ERR("ORACLE", "Failed to read selector");
    return;
  }
#ifdef CROSSPOINT_UPDATE_UI_ORACLE
  if (uiUpdateOracleEnter(renderer, input, std::string_view(selector, size))) return;
#endif
  const auto selected = uiOracleCase(std::string_view(selector, size));
  switch (selected) {
    case UiOracleCase::WifiSave:
    case UiOracleCase::WifiForget:
      wifiCase = selected;
      return;
    case UiOracleCase::OpdsBrowse:
    case UiOracleCase::OpdsEmpty:
    case UiOracleCase::OpdsAuth:
    case UiOracleCase::OpdsError:
    case UiOracleCase::OpdsLoading:
    case UiOracleCase::OpdsDownload:
    case UiOracleCase::OpdsBytes: {
      const uint8_t fixture = selected == UiOracleCase::OpdsBrowse     ? 1
                              : selected == UiOracleCase::OpdsEmpty    ? 2
                              : selected == UiOracleCase::OpdsAuth     ? 3
                              : selected == UiOracleCase::OpdsError    ? 4
                              : selected == UiOracleCase::OpdsLoading  ? 5
                              : selected == UiOracleCase::OpdsDownload ? 6
                                                                       : 7;
      if (!xp_opds_oracle_launch(fixture)) LOG_ERR("ORACLE", "OOM: OPDS activity");
      return;
    }
    case UiOracleCase::PluginBrowse:
    case UiOracleCase::PluginXml:
    case UiOracleCase::PluginLists:
    case UiOracleCase::PluginEmpty:
    case UiOracleCase::PluginError:
    case UiOracleCase::PluginLoading:
    case UiOracleCase::PluginWifi:
    case UiOracleCase::PluginSearch:
    case UiOracleCase::PluginDownload:
    case UiOracleCase::PluginDone:
    case UiOracleCase::PluginNoToken:
    case UiOracleCase::PluginAuth: {
      constexpr UiOracleCase order[] = {
          UiOracleCase::PluginBrowse, UiOracleCase::PluginXml,     UiOracleCase::PluginLists,
          UiOracleCase::PluginEmpty,  UiOracleCase::PluginError,   UiOracleCase::PluginLoading,
          UiOracleCase::PluginWifi,   UiOracleCase::PluginSearch,  UiOracleCase::PluginDownload,
          UiOracleCase::PluginDone,   UiOracleCase::PluginNoToken, UiOracleCase::PluginAuth};
      uint8_t fixture = 0;
      while (order[fixture] != selected) ++fixture;
      if (!xp_plugin_oracle_launch(fixture + 1)) LOG_ERR("ORACLE", "OOM: plugin fixture");
      return;
    }
    case UiOracleCase::HubDownload:
    case UiOracleCase::HubDone:
    case UiOracleCase::HubError:
    case UiOracleCase::HubLoading: {
      const uint8_t fixture = selected == UiOracleCase::HubDownload ? 1
                              : selected == UiOracleCase::HubDone   ? 2
                              : selected == UiOracleCase::HubError  ? 3
                                                                    : 4;
      if (!xp_app_oracle_hub(fixture)) LOG_ERR("ORACLE", "OOM: plugin fixture");
      return;
    }
    case UiOracleCase::KOReaderSync:
    case UiOracleCase::KOReaderAuth:
      UiOracleKOReader::enter(renderer, input, std::string_view(selector, size));
      return;
    // Settings-family fixtures bypass only the parent capability gate.
    case UiOracleCase::SettingsHomeButton: {
      auto activity = makeUniqueNoThrow<HomeButtonSettingsActivity>(renderer, input);
      if (!activity) {
        LOG_ERR("ORACLE", "OOM: Home button settings");
        return;
      }
      activityManager.replaceActivity(std::move(activity));
      return;
    }
    case UiOracleCase::Invalid:
      LOG_ERR("ORACLE", "Rejected unknown selector");
      return;
    case UiOracleCase::DetailsPlain:
    case UiOracleCase::DetailsHtml:
    case UiOracleCase::DetailsCover:
      openDetails(renderer, input, selected);
      return;
    case UiOracleCase::FrontlightMono:
    case UiOracleCase::FrontlightWarm: {
      uiOracleFrontlight.configure(selected == UiOracleCase::FrontlightWarm);
      // The sheet preserves the framebuffer below it; finish Home before pushing.
      activityManager.loop();
      const auto started = millis();
      while (!activityManager.isForegroundHomeShown()) {
        if (millis() - started > 10000) {
          LOG_ERR("ORACLE", "Home did not finish painting");
          return;
        }
        delay(1);
      }
      if (!xp_app_push_frontlight()) LOG_ERR("ORACLE", "OOM: Frontlight activity");
      return;
    }
  }
}
