"""Exact X3 prefixes for the joined replay ceilings approved 23 Dec 2026."""

import replay_owners as owners

LOOP_START = (
    "vPortTaskWrapper",
    "loopTask(void*)",
    "loop()",
    "ActivityManager::loop()",
    "xp_app_loop",
)
TOAST_CAPTURE = (
    "xp_plugin_drain_all",
    "xp_ffi::plugin::drain::drain_file",
    "xp_ffi::plugin::drain::replay",
    "pluginevents::(anonymous namespace)::Delivery::operation(void*, unsigned long, unsigned long long)",
    "BaseTheme::drawPopup(GfxRenderer const&, char const*) const",
    "(anonymous namespace)::drawSourcePopup(GfxRenderer const&, PopupRequest const&, PresentationSource const*) [clone .constprop.0]",
    "(anonymous namespace)::drawSourcePopup(GfxRenderer const&, PopupRequest const&, PresentationSource const*)::{lambda()#1}::operator()() const",
    "presentTransientPopup(GfxRenderer&, PopupRequest const&)",
    "(anonymous namespace)::PopupPresentation::capture(bool, bool, bool, bool, bool)",
)
WIFI_POLL = LOOP_START + (
    "<xp_ffi::app::App>::activity_loop",
    "xp_ffi::app::wifi::poll",
    "<xp_ui::network::wifi_owner::Wifi<xp_ffi::app::wifi::NativeHost>>::run",
    "<xp_ui::network::wifi::State>::apply::<xp_ui::network::wifi_owner::effects::Call<xp_ffi::app::wifi::NativeHost>>",
    "<xp_ui::network::wifi_owner::effects::Call<xp_ffi::app::wifi::NativeHost> as xp_ui::network::wifi::EffectHost>::call",
    "<xp_ui::network::wifi_owner::effects::Call<xp_ffi::app::wifi::NativeHost>>::perform",
    "<xp_ui::network::wifi_owner::effects::Call<xp_ffi::app::wifi::NativeHost>>::connected",
    owners.AFTER_JOIN,
) + TOAST_CAPTURE
PRE_SLEEP = LOOP_START + ("xp_ffi::app::driver::sleep_events", owners.BEFORE_SLEEP) + TOAST_CAPTURE
SETTINGS_OPTION = (
    "vPortTaskWrapper",
    "ActivityManager::renderTaskTrampoline(void*)",
    "ActivityManager::renderTaskLoop()",
    "xp_app_render",
    "<xp_ffi::app::settings::section::Editor as xp_ffi::app::Session>::render",
    owners.SECTION,
    owners.TEXT_POPUP,
    "ReaderOptionAccess::request(PresentationSource const*, OptionPopup const*, long, void (*)(GfxRenderer const&))",
)

# The full and direct popup paths share the final capture. A third path
# borrows rows at the draw lambda, before presentation.
DRAW_SOURCE = TOAST_CAPTURE[-4:-2]
CAPTURE = TOAST_CAPTURE[-2:]
DRAW = (owners.POPUP_DRAW, "xp_native_popup_band")
POPUP = DRAW + DRAW_SOURCE + CAPTURE
DIRECT = DRAW + CAPTURE
JOIN_TOAST = (owners.AFTER_JOIN,) + TOAST_CAPTURE

ACTIVITY = (
    "<xp_ffi::app::App>::activity_loop",
)
DEFINITION = (
    "<xp_ffi::app::App>::definition_input",
)
DRAIN = (
    "<xp_ui::app::Application<xp_ffi::app::Owner>>::drain::<xp_ffi::app::App>",
)
SLEEP_EVENT = (
    "enterDeepSleep(bool, unsigned int*, unsigned char)",
    "ActivityManager::goToSleep(bool)",
    "(anonymous namespace)::send(XpAppEvent const&)",
    "xp_app_event",
)
POP = (
    "<xp_ui::app::Application<xp_ffi::app::Owner>>::pop::<xp_ffi::app::App>",
)
DEFINITION_RESULT = (
    "xp_ffi::app::definition::with_result::<<xp_ui::app::Application<xp_ffi::app::Owner>>::pop<xp_ffi::app::App>::{closure#0}>",
)
KEY_RESULT = (
    "xp_ffi::app::keyboard::with_result::<<xp_ui::app::Application<xp_ffi::app::Owner>>::pop<xp_ffi::app::App>::{closure#0}>",
)
CHILD_RESULT = (
    "xp_ffi::app::receive_child_result::<<xp_ui::app::Application<xp_ffi::app::Owner>>::pop<xp_ffi::app::App>::{closure#0}>",
)
DELIVER = (
    "<xp_ui::app::Application<xp_ffi::app::Owner>>::pop::<xp_ffi::app::App>::{closure#0}",
    "<xp_ffi::app::App as xp_ui::app::Services<xp_ffi::app::Owner>>::deliver_result",
)

DRAIN_ACTIVITY = LOOP_START + ACTIVITY + DRAIN
DRAIN_DEFINITION = LOOP_START + ACTIVITY + DEFINITION + DRAIN
INPUT_RETURN = DRAIN_DEFINITION + POP + DEFINITION_RESULT + DELIVER
POP_ACTIVITY = DRAIN_ACTIVITY + POP
PLAIN_RETURN = POP_ACTIVITY + DELIVER
DEFINITION_RETURN = POP_ACTIVITY + DEFINITION_RESULT + DELIVER
KEY_RETURN = POP_ACTIVITY + KEY_RESULT + DELIVER
CHILD_RETURN = POP_ACTIVITY + CHILD_RESULT + DELIVER

ENTER = (
    "<xp_ffi::app::App as xp_ui::app::Services<xp_ffi::app::Owner>>::enter",
    "<xp_ffi::app::epub::manual_sync::ManualSync>::enter",
)
JOINED = (
    "<xp_ffi::app::epub::manual_sync::ManualSync>::joined",
)
SYNC = (
    "<xp_ffi::app::epub::manual_sync::ManualSync>::event",
    "xp_ui_koreader_sync",
)

SYNC_ENTER = ENTER + SYNC + JOIN_TOAST
SYNC_JOINED = JOINED + SYNC + JOIN_TOAST
EDITOR_RETURN = INPUT_RETURN + (owners.SECTION_RESULT,) + POPUP

TRANSFER_RETURN = (
    owners.TRANSFER + "returned",
    "<xp_ffi::app::transfer::Transfer>::run",
)
EXIT = (
    "<xp_ui::app::Application<xp_ffi::app::Owner>>::pop::<xp_ffi::app::App>::{closure#0}",
    "<xp_ui::app::Application<xp_ffi::app::Owner>>::exit_current::<xp_ffi::app::App>",
    "<xp_ffi::app::App as xp_ui::app::Services<xp_ffi::app::Owner>>::exit",
    owners.TRANSFER + "exit",
    "<xp_ffi::app::transfer::Transfer>::run",
)
CALIBRE = (
    "<xp_ffi::app::transfer::Run as xp_ui::network::calibre::Effects>::call",
)
PUBLISH = (
    "<xp_ffi::app::transfer::Run as xp_ui::network::calibre::Effects>::publish",
)
WEB = (
    "<xp_ffi::app::transfer::Run as xp_ui::network::web::Effects>::call",
)
CALIBRE_START = (
    "<xp_ui::network::calibre::State>::start::<xp_ffi::app::transfer::Run>",
)
MODE = (
    "<xp_ui::network::web::State>::mode_selected::<xp_ffi::app::transfer::Run>",
)
START = (
    "<xp_ui::network::web::State>::start::<xp_ffi::app::transfer::Run>",
)

PUSH_FAILURE = (owners.TRANSFER_RUN + "push", owners.TRANSFER_FAILURE)
FAILURE = (owners.TRANSFER_FAILURE,)
RESTART = (owners.TRANSFER_RUN + "restart",)

INPUT = INPUT_RETURN + TRANSFER_RETURN
PLAIN = PLAIN_RETURN + TRANSFER_RETURN
DEFINITION_POP = DEFINITION_RETURN + TRANSFER_RETURN
KEY = KEY_RETURN + TRANSFER_RETURN
CHILD = CHILD_RETURN + TRANSFER_RETURN
CHILD_EXIT = POP_ACTIVITY + CHILD_RESULT + EXIT

RENDER = SETTINGS_OPTION[:4]
OPTION = SETTINGS_OPTION[-2:]
CATALOG = (
    "<xp_ffi::app::catalog::device::Screen as xp_ffi::app::Session>::render",
)
KO_SETTINGS = (
    "<xp_ffi::app::ko_settings::Editor>::render",
)

LOAD_COVERS = RENDER + ("<xp_ffi::app::home::Home>::load_covers",)
PROGRESS = ("<xp_ffi::app::abi::Resources>::popup_progress", "xp_native_popup_band")
RESTORE = (
    "xp_native_home_restore_cover_underlay",
    "restorePopupUnderlay(GfxRenderer&, PresentationSource const*)",
)

# Each entry names one exact prefix. The two D1 paths also have labels
# in the original production inventory. They share only the continuation.
TRANSFER = (
    ("input-calibre-push-failure", INPUT + CALIBRE + PUSH_FAILURE + POPUP, 7440),
    ("input-calibre-restart", INPUT + CALIBRE + RESTART + POPUP, 7424),
    ("input-publish-failure", INPUT + PUBLISH + FAILURE + POPUP, 7440),
    ("input-web-push-failure", INPUT + WEB + PUSH_FAILURE + POPUP, 7456),
    ("input-web-restart", INPUT + WEB + RESTART + POPUP, 7440),
    ("input-web-failure", INPUT + WEB + FAILURE + POPUP, 7424),
    ("input-calibre-start-calibre-push-failure", INPUT + CALIBRE_START + CALIBRE + PUSH_FAILURE + POPUP, 7456),
    ("input-calibre-start-calibre-restart", INPUT + CALIBRE_START + CALIBRE + RESTART + POPUP, 7440),
    ("input-mode-web-push-failure", INPUT + MODE + WEB + PUSH_FAILURE + POPUP, 7488),
    ("input-mode-web-push-failure-direct", INPUT + MODE + WEB + PUSH_FAILURE + DIRECT, 7408),
    ("input-mode-web-restart", INPUT + MODE + WEB + RESTART + POPUP, 7472),
    ("input-mode-web-failure", INPUT + MODE + WEB + FAILURE + POPUP, 7456),
    ("input-mode-start-web-push-failure", INPUT + MODE + START + WEB + PUSH_FAILURE + POPUP, 7520),
    ("input-mode-start-web-push-failure-direct", INPUT + MODE + START + WEB + PUSH_FAILURE + DIRECT, 7440),
    ("input-mode-start-web-restart", INPUT + MODE + START + WEB + RESTART + POPUP, 7504),
    ("input-mode-start-web-restart-direct", INPUT + MODE + START + WEB + RESTART + DIRECT, 7424),
    ("input-mode-start-web-failure", INPUT + MODE + START + WEB + FAILURE + POPUP, 7488),
    ("input-mode-start-web-failure-direct", INPUT + MODE + START + WEB + FAILURE + DIRECT, 7408),
    ("input-mode-start-web-join-toast", INPUT + MODE + START + WEB + JOIN_TOAST, 8784),
    ("input-start-web-push-failure", INPUT + START + WEB + PUSH_FAILURE + POPUP, 7488),
    ("input-start-web-push-failure-direct", INPUT + START + WEB + PUSH_FAILURE + DIRECT, 7408),
    ("input-start-web-restart", INPUT + START + WEB + RESTART + POPUP, 7472),
    ("input-start-web-failure", INPUT + START + WEB + FAILURE + POPUP, 7456),
    ("input-start-web-join-toast", INPUT + START + WEB + JOIN_TOAST, 8752),
    ("plain-mode-start-web-join-toast", PLAIN + MODE + START + WEB + JOIN_TOAST, 8640),
    ("plain-start-web-join-toast", PLAIN + START + WEB + JOIN_TOAST, 8608),
    ("definition-mode-web-push-failure", DEFINITION_POP + MODE + WEB + PUSH_FAILURE + POPUP, 7408),
    ("definition-mode-start-web-push-failure", DEFINITION_POP + MODE + START + WEB + PUSH_FAILURE + POPUP, 7440),
    ("definition-mode-start-web-restart", DEFINITION_POP + MODE + START + WEB + RESTART + POPUP, 7424),
    ("definition-mode-start-web-failure", DEFINITION_POP + MODE + START + WEB + FAILURE + POPUP, 7408),
    ("definition-mode-start-web-join-toast", DEFINITION_POP + MODE + START + WEB + JOIN_TOAST, 8704),
    ("definition-start-web-push-failure", DEFINITION_POP + START + WEB + PUSH_FAILURE + POPUP, 7408),
    ("definition-start-web-join-toast", DEFINITION_POP + START + WEB + JOIN_TOAST, 8672),
    ("keyboard-mode-start-web-push-failure", KEY + MODE + START + WEB + PUSH_FAILURE + POPUP, 7408),
    ("keyboard-mode-start-web-join-toast", KEY + MODE + START + WEB + JOIN_TOAST, 8672),
    ("keyboard-start-web-join-toast", KEY + START + WEB + JOIN_TOAST, 8640),
    ("child-mode-web-push-failure", CHILD + MODE + WEB + PUSH_FAILURE + POPUP, 7408),
    ("child-mode-start-web-push-failure", CHILD + MODE + START + WEB + PUSH_FAILURE + POPUP, 7440),
    ("child-mode-start-web-restart", CHILD + MODE + START + WEB + RESTART + POPUP, 7424),
    ("child-mode-start-web-failure", CHILD + MODE + START + WEB + FAILURE + POPUP, 7408),
    ("d1-transfer-nonselection-noop", CHILD + MODE + START + WEB + JOIN_TOAST, 8704),
    ("child-start-web-push-failure", CHILD + START + WEB + PUSH_FAILURE + POPUP, 7408),
    ("child-start-web-join-toast", CHILD + START + WEB + JOIN_TOAST, 8672),
    ("d1-transfer-child-exit", CHILD_EXIT + MODE + START + WEB + RESTART + POPUP, 7408),
)

MANUAL_SYNC = (
    ("input-enter", DRAIN_DEFINITION + SYNC_ENTER, 8480),
    ("input-joined", INPUT_RETURN + SYNC_JOINED, 8768),
    ("enter", DRAIN_ACTIVITY + SYNC_ENTER, 8400),
    ("plain-joined", PLAIN_RETURN + SYNC_JOINED, 8624),
    ("definition-joined", DEFINITION_RETURN + SYNC_JOINED, 8688),
    ("keyboard-joined", KEY_RETURN + SYNC_JOINED, 8656),
    ("child-joined", CHILD_RETURN + SYNC_JOINED, 8688),
    ("sleep-enter", LOOP_START + SLEEP_EVENT + DRAIN + SYNC_ENTER, 8400),
)

HOME = (
    ("draw-capture", LOAD_COVERS + POPUP, 6672),
    ("draw-direct", LOAD_COVERS + DIRECT, 6592),
    ("progress-capture", LOAD_COVERS + PROGRESS + DRAW_SOURCE + CAPTURE, 6656),
    ("progress-direct", LOAD_COVERS + PROGRESS + CAPTURE, 6576),
    ("draw-rows", LOAD_COVERS + DRAW + DRAW_SOURCE, 6496),
    ("progress-rows", LOAD_COVERS + PROGRESS + DRAW_SOURCE, 6480),
    ("restore", LOAD_COVERS + RESTORE, 6176),
)

RETURN_POPUPS = (
    ("xp_hub_replay", EDITOR_RETURN, 7424),
    ("xp_opds_replay", EDITOR_RETURN, 7424),
    ("xp_plugin_catalog_replay", EDITOR_RETURN, 7440),
)

OPTIONS = (
    ("xp_catalog_replay", RENDER + CATALOG + OPTION, 6272),
    ("xp_ko_settings_replay", RENDER + KO_SETTINGS + OPTION, 6256),
)
