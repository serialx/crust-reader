"""Join the network UI fixture to the production server in the same translation unit."""

from extract import ROOT

UI = ROOT / "test/ui_network"


def generate_activity():
    # Keep fake UI devices local. Only the real server, its radio and event log
    # cross the namespace boundary.
    effects = (UI / "effects.cpp").read_text()
    includes, leaves = effects.split("static uint32_t nowMs;", 1)
    leaves = leaves[:leaves.index("enum class WebServerActivityState")]
    leaves = leaves[:leaves.index("struct CrossPointWebServer {")] + leaves.split(
        "CrossPointWebServer::Status CrossPointWebServer::nextStatus{};", 1)[1]
    leaves = leaves.replace("static std::vector<std::string> transcript;", "auto& transcript = host::trace;")
    leaves = leaves.replace('record("child-wifi");', """
        if constexpr (std::is_same_v<T, WifiSelectionActivity>) record("child-wifi");
        else if constexpr (std::is_same_v<T, NetworkModeSelectionActivity>) record("child-modes");
        else std::abort();""")
    leaves = leaves.replace("::renderer", "transfer::renderer")
    leaves = leaves.replace("modeValue = m;", "modeValue = m; ::WiFi.mode = m;")
    leaves = leaves.replace("void refreshIfDirty() {}", 'void refreshIfDirty() { record("font-refresh"); }')
    leaves = leaves.replace("void applyUiFont(GfxRenderer&, const char*) {}",
                            'void applyUiFont(GfxRenderer&, const char*) { record("font-bind"); }')

    path = ROOT / "test/web_wire/legacy/src/activities/network/CrossPointWebServerActivity.cpp"
    source = path.read_text()
    # Use the actual DNS helpers, cancel callback, child continuations and
    # server reset. The render adapter is covered by ui_network_web_input.
    methods = source[source.index("namespace {"):source.index("bool CrossPointWebServerActivity::rustSceneCurrent")]
    watchdog = "    case XP_UI_WEB_WATCHDOG:"
    assert methods.count(watchdog) == 1
    # The clock of this fixture stands still, so a pass never looks at the contacts.
    methods = methods.replace(watchdog, "    case XP_UI_WEB_GIVE_WAY:\n      return 0;\n" + watchdog)
    leaves = leaves[:leaves.index("constexpr const char* AP_SSID")] + leaves[leaves.index("enum class DNSReplyCode"):]
    leaves = leaves[:leaves.index("DNSServer* dnsServer")]
    header = path.with_suffix(".h").read_text()
    header = header[header.index("class CrossPointWebServerActivity final"):].replace(
        "class CrossPointWebServerActivity final", "struct CrossPointWebServerActivity final")
    return "\n".join([includes, '#include "xp_ui_network.h"', '#include "CatalogPhysical.h"',
                      "#undef LOG_DBG", "#undef LOG_INF", "#undef LOG_ERR",
                      "#include <type_traits>", "namespace transfer {",
                      "struct WifiSelectionActivity; struct NetworkModeSelectionActivity;",
                      "static uint32_t nowMs;", leaves,
                      '#include "TransferAdapter.h"', header, methods,
                      '#include "TransferCases.h"', "}  // namespace transfer",
                      "int main() { transfer::check(); }"])
