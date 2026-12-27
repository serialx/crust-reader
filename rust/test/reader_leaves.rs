// SAFETY(unsafe_code): The type assertions match the host reader callback signatures without invoking them.
// Host fixtures still supply the legacy leaves. Check each field against its C slot.
const _: fn(&XpEpubLeaves) = |leaves| {
    let _: unsafe extern "C" fn(*mut core::ffi::c_void, EndPhase, *mut XpEpubEndInput) =
        leaves.end_input;
    let _: unsafe extern "C" fn(*const app_abi::Book) = leaves.recents_add;
    let _: unsafe extern "C" fn(XpAppText, i32, u8, i8) -> i32 = leaves.font_text_advance;
};

const _: () = {
    let pointer = core::mem::size_of::<usize>();
    assert!(core::mem::offset_of!(XpEpubLeaves, paint_dither) == leaf_index(18) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, paint_status) == leaf_index(20) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, fonts_release_caches) == leaf_index(24) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, fonts_prewarm_begin) == leaf_index(25) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, fonts_prewarm_drop) == leaf_index(27) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, settings_save) == leaf_index(39) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, input_services) == leaf_index(40) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, radio_status) == leaf_index(57) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, radio_before_build) == leaf_index(58) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, radio_settle_start) == leaf_index(59) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, radio_holds_heap) == leaf_index(60) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, radio_after_paint) == leaf_index(61) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, radio_switch_off) == leaf_index(62) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, radio_request_connect) == leaf_index(63) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, trusted_now) == leaf_index(64) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, trusted_sync) == leaf_index(65) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, child_text_settings) == leaf_index(69) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, child_wifi) == leaf_index(71) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, child_sync) == leaf_index(72) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, popup_paint) == leaf_index(79) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, end_open) == leaf_index(81) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, end_close) == leaf_index(82) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, end_load) == leaf_index(83) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, end_menu_active) == leaf_index(84) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, end_input) == leaf_index(85) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, end_view) == leaf_index(86) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, recents_remove) == leaf_index(87) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, recents_add) == leaf_index(88) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, recents_update_path) == leaf_index(89) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, state_save) == leaf_index(93) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, has_exit_subscriber) == leaf_index(95) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, subscribers) == leaf_index(96) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, document_id) == leaf_index(97) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, emit_open) == leaf_index(98) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, emit_exit) == leaf_index(99) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, emit_session) == leaf_index(100) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, font_text_advance) == leaf_index(102) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, build_metrics) == leaf_index(110) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, font_line_height) == leaf_index(113) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, font_codepoint) == leaf_index(115) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, font_ascent) == leaf_index(124) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, child_list_icon) == leaf_index(164) * pointer);
};

const _: () = {
    let pointer = core::mem::size_of::<usize>();
    assert!(core::mem::offset_of!(XpEpubLeaves, settings_snapshot) == leaf_index(30) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, settings_render_spec) == leaf_index(31) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, settings_orientation) == leaf_index(32) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, settings_font_size) == leaf_index(33) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, settings_line_spacing) == leaf_index(34) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, settings_alignment) == leaf_index(35) * pointer);
    assert!(
        core::mem::offset_of!(XpEpubLeaves, settings_focus_reading) == leaf_index(36) * pointer
    );
    assert!(core::mem::offset_of!(XpEpubLeaves, settings_inversion) == leaf_index(37) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, settings_ble_enabled) == leaf_index(38) * pointer);
};

const _: () = {
    let pointer = core::mem::size_of::<usize>();
    assert!(core::mem::offset_of!(XpEpubLeaves, state_open_path) == leaf_index(90) * pointer);
    assert!(core::mem::offset_of!(XpEpubLeaves, state_set_open_path) == leaf_index(91) * pointer);
    assert!(
        core::mem::offset_of!(XpEpubLeaves, state_reset_reader_count) == leaf_index(92) * pointer
    );
    assert!(core::mem::offset_of!(XpEpubLeaves, state_save) == leaf_index(93) * pointer);
};
