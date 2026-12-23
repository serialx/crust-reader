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
    owners.TOAST,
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
    owners.AFTER_JOIN,
) + TOAST_CAPTURE
SETTINGS_OPTION = (
    "vPortTaskWrapper",
    "ActivityManager::renderTaskTrampoline(void*)",
    "ActivityManager::renderTaskLoop()",
    "xp_app_render",
    "<xp_ffi::app::settings::section::Editor as xp_ffi::app::Session>::render",
    owners.SECTION,
    owners.TEXT_POPUP,
    owners.OPTION,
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

JOINED = (
    "<xp_ffi::app::epub::manual_sync::ManualSync>::joined",
)
SYNC = (
    "<xp_ffi::app::epub::manual_sync::ManualSync>::event",
    "xp_ui_koreader_sync",
)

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
    ("input-calibre-push-failure", INPUT + CALIBRE + PUSH_FAILURE + POPUP, 8320),
    ("input-calibre-restart", INPUT + CALIBRE + RESTART + POPUP, 8304),
    ("input-publish-failure", INPUT + PUBLISH + FAILURE + POPUP, 8320),
    ("input-web-push-failure", INPUT + WEB + PUSH_FAILURE + POPUP, 8336),
    ("input-web-restart", INPUT + WEB + RESTART + POPUP, 8320),
    ("input-web-failure", INPUT + WEB + FAILURE + POPUP, 8304),
    ("input-calibre-start-calibre-push-failure", INPUT + CALIBRE_START + CALIBRE + PUSH_FAILURE + POPUP, 8336),
    ("input-calibre-start-calibre-restart", INPUT + CALIBRE_START + CALIBRE + RESTART + POPUP, 8320),
    ("input-mode-web-push-failure", INPUT + MODE + WEB + PUSH_FAILURE + POPUP, 8368),
    ("input-mode-web-push-failure-direct", INPUT + MODE + WEB + PUSH_FAILURE + DIRECT, 8288),
    ("input-mode-web-restart", INPUT + MODE + WEB + RESTART + POPUP, 8352),
    ("input-mode-web-failure", INPUT + MODE + WEB + FAILURE + POPUP, 8336),
    ("input-mode-start-web-push-failure", INPUT + MODE + START + WEB + PUSH_FAILURE + POPUP, 8400),
    ("input-mode-start-web-push-failure-direct", INPUT + MODE + START + WEB + PUSH_FAILURE + DIRECT, 8320),
    ("input-mode-start-web-restart", INPUT + MODE + START + WEB + RESTART + POPUP, 8384),
    ("input-mode-start-web-restart-direct", INPUT + MODE + START + WEB + RESTART + DIRECT, 8304),
    ("input-mode-start-web-failure", INPUT + MODE + START + WEB + FAILURE + POPUP, 8368),
    ("input-mode-start-web-failure-direct", INPUT + MODE + START + WEB + FAILURE + DIRECT, 8288),
    ("input-mode-start-web-join-toast", INPUT + MODE + START + WEB + JOIN_TOAST, 8720),
    ("input-start-web-push-failure", INPUT + START + WEB + PUSH_FAILURE + POPUP, 8368),
    ("input-start-web-push-failure-direct", INPUT + START + WEB + PUSH_FAILURE + DIRECT, 8288),
    ("input-start-web-restart", INPUT + START + WEB + RESTART + POPUP, 8352),
    ("input-start-web-failure", INPUT + START + WEB + FAILURE + POPUP, 8336),
    ("input-start-web-join-toast", INPUT + START + WEB + JOIN_TOAST, 8688),
    ("plain-mode-start-web-join-toast", PLAIN + MODE + START + WEB + JOIN_TOAST, 8576),
    ("plain-start-web-join-toast", PLAIN + START + WEB + JOIN_TOAST, 8544),
    ("definition-mode-web-push-failure", DEFINITION_POP + MODE + WEB + PUSH_FAILURE + POPUP, 8288),
    ("definition-mode-start-web-push-failure", DEFINITION_POP + MODE + START + WEB + PUSH_FAILURE + POPUP, 8320),
    ("definition-mode-start-web-restart", DEFINITION_POP + MODE + START + WEB + RESTART + POPUP, 8304),
    ("definition-mode-start-web-failure", DEFINITION_POP + MODE + START + WEB + FAILURE + POPUP, 8288),
    ("definition-mode-start-web-join-toast", DEFINITION_POP + MODE + START + WEB + JOIN_TOAST, 8640),
    ("definition-start-web-push-failure", DEFINITION_POP + START + WEB + PUSH_FAILURE + POPUP, 8288),
    ("definition-start-web-join-toast", DEFINITION_POP + START + WEB + JOIN_TOAST, 8608),
    ("keyboard-mode-start-web-push-failure", KEY + MODE + START + WEB + PUSH_FAILURE + POPUP, 8288),
    ("keyboard-mode-start-web-join-toast", KEY + MODE + START + WEB + JOIN_TOAST, 8608),
    ("keyboard-start-web-join-toast", KEY + START + WEB + JOIN_TOAST, 8576),
    ("child-mode-web-push-failure", CHILD + MODE + WEB + PUSH_FAILURE + POPUP, 8288),
    ("child-mode-start-web-push-failure", CHILD + MODE + START + WEB + PUSH_FAILURE + POPUP, 8320),
    ("child-mode-start-web-restart", CHILD + MODE + START + WEB + RESTART + POPUP, 8304),
    ("child-mode-start-web-failure", CHILD + MODE + START + WEB + FAILURE + POPUP, 8288),
    ("d1-transfer-nonselection-noop", CHILD + MODE + START + WEB + JOIN_TOAST, 8640),
    ("child-start-web-push-failure", CHILD + START + WEB + PUSH_FAILURE + POPUP, 8288),
    ("child-start-web-join-toast", CHILD + START + WEB + JOIN_TOAST, 8608),
    ("d1-transfer-child-exit", CHILD_EXIT + MODE + START + WEB + RESTART + POPUP, 8288),
)

MANUAL_SYNC = (
    ("input-joined", INPUT_RETURN + SYNC_JOINED, 8752),
    ("plain-joined", PLAIN_RETURN + SYNC_JOINED, 8608),
    ("definition-joined", DEFINITION_RETURN + SYNC_JOINED, 8672),
    ("keyboard-joined", KEY_RETURN + SYNC_JOINED, 8640),
    ("child-joined", CHILD_RETURN + SYNC_JOINED, 8672),
)

HOME = (
    ("draw-capture", LOAD_COVERS + POPUP, 7584),
    ("draw-direct", LOAD_COVERS + DIRECT, 7504),
    ("progress-capture", LOAD_COVERS + PROGRESS + DRAW_SOURCE + CAPTURE, 7744),
    ("progress-direct", LOAD_COVERS + PROGRESS + CAPTURE, 7664),
    ("draw-rows", LOAD_COVERS + DRAW + DRAW_SOURCE, 7600),
    ("progress-rows", LOAD_COVERS + PROGRESS + DRAW_SOURCE, 7760),
    ("restore", LOAD_COVERS + RESTORE, 7616),
)

RETURN_POPUPS = (
    ("xp_hub_replay", EDITOR_RETURN, 8288),
    ("xp_opds_replay", EDITOR_RETURN, 8288),
    ("xp_plugin_catalog_replay", EDITOR_RETURN, 8304),
)

OPTIONS = (
    ("xp_catalog_replay", RENDER + CATALOG + OPTION, 7536),
    ("xp_ko_settings_replay", RENDER + KO_SETTINGS + OPTION, 7520),
)
