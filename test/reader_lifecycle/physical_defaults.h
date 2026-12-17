#pragma once
#include <xp_epub_session.h>

#include <cstdio>
#include <cstdlib>

#include "app_leaves.h"
#include "epub_fixture_abi.h"
#include "legacy_page_fixture.h"

template <typename F, unsigned Slot>
struct AppFixtureUnexpected;
template <unsigned Slot, typename R, typename... A>
struct AppFixtureUnexpected<R (*)(A...), Slot> {
  [[noreturn]] static R call(A...) {
    std::fprintf(stderr, "Unexpected physical callback slot %u\n", Slot);
    std::abort();
  }
};

inline XpEpubLeaves unexpectedEpubLeaves() {
  XpEpubLeaves value{};
  static_assert(sizeof(XpEpubLeaves) == xpTestEpubLeafCount * sizeof(void (*)()));
  value.render_margins = &AppFixtureUnexpected<decltype(value.render_margins), 5>::call;
  value.render_geometry = &AppFixtureUnexpected<decltype(value.render_geometry), 6>::call;
  value.render_restore_bw = &AppFixtureUnexpected<decltype(value.render_restore_bw), 7>::call;
  value.render_discard_bw = &AppFixtureUnexpected<decltype(value.render_discard_bw), 8>::call;
  value.render_orientation = &AppFixtureUnexpected<decltype(value.render_orientation), 9>::call;
  value.loan_count = &AppFixtureUnexpected<decltype(value.loan_count), 13>::call;

  value.protection_open = &AppFixtureUnexpected<decltype(value.protection_open), 18>::call;
  value.protection_close = &AppFixtureUnexpected<decltype(value.protection_close), 19>::call;
  value.protection_encrypted = &AppFixtureUnexpected<decltype(value.protection_encrypted), 20>::call;
  value.protection_size = &AppFixtureUnexpected<decltype(value.protection_size), 21>::call;
  value.protection_stream = &AppFixtureUnexpected<decltype(value.protection_stream), 22>::call;
  value.file_seek = &AppFixtureUnexpected<decltype(value.file_seek), 23>::call;
  value.file_size = &AppFixtureUnexpected<decltype(value.file_size), 24>::call;
  value.path_remove_tree = &AppFixtureUnexpected<decltype(value.path_remove_tree), 25>::call;
  value.storage_read_release = &AppFixtureUnexpected<decltype(value.storage_read_release), 28>::call;
  value.paint_dither = &AppFixtureUnexpected<decltype(value.paint_dither), 62>::call;
  value.paint_pixel = &AppFixtureUnexpected<decltype(value.paint_pixel), 63>::call;
  value.paint_status = &AppFixtureUnexpected<decltype(value.paint_status), 64>::call;
  value.fonts_ensure_loaded = &AppFixtureUnexpected<decltype(value.fonts_ensure_loaded), 67>::call;
  value.fonts_release_caches = &AppFixtureUnexpected<decltype(value.fonts_release_caches), 68>::call;
  value.fonts_prewarm_begin = &AppFixtureUnexpected<decltype(value.fonts_prewarm_begin), 69>::call;
  value.fonts_prewarm_finish_scan = &AppFixtureUnexpected<decltype(value.fonts_prewarm_finish_scan), 70>::call;
  value.fonts_prewarm_drop = &AppFixtureUnexpected<decltype(value.fonts_prewarm_drop), 71>::call;
  value.fonts_take_corrupt_notice = &AppFixtureUnexpected<decltype(value.fonts_take_corrupt_notice), 72>::call;
#ifndef XP_SD_FONT_CATALOG
  value.font_sizes = &AppFixtureUnexpected<decltype(value.font_sizes), 73>::call;
#endif
  value.settings_snapshot = &AppFixtureUnexpected<decltype(value.settings_snapshot), 74>::call;
  value.settings_render_spec = &AppFixtureUnexpected<decltype(value.settings_render_spec), 75>::call;
  value.settings_orientation = &AppFixtureUnexpected<decltype(value.settings_orientation), 76>::call;
  value.settings_font_size = &AppFixtureUnexpected<decltype(value.settings_font_size), 77>::call;
  value.settings_line_spacing = &AppFixtureUnexpected<decltype(value.settings_line_spacing), 78>::call;
  value.settings_alignment = &AppFixtureUnexpected<decltype(value.settings_alignment), 79>::call;
  value.settings_focus_reading = &AppFixtureUnexpected<decltype(value.settings_focus_reading), 80>::call;
  value.settings_inversion = &AppFixtureUnexpected<decltype(value.settings_inversion), 81>::call;
  value.settings_ble_enabled = &AppFixtureUnexpected<decltype(value.settings_ble_enabled), 82>::call;
  value.settings_save = &AppFixtureUnexpected<decltype(value.settings_save), 83>::call;
  value.input_services = &AppFixtureUnexpected<decltype(value.input_services), 84>::call;
  value.input_facts = &AppFixtureUnexpected<decltype(value.input_facts), 85>::call;
  value.input_pressed = &AppFixtureUnexpected<decltype(value.input_pressed), 86>::call;
  value.input_screen_point = &AppFixtureUnexpected<decltype(value.input_screen_point), 87>::call;
  value.input_screen_tap = &AppFixtureUnexpected<decltype(value.input_screen_tap), 88>::call;
  value.input_raw_contact = &AppFixtureUnexpected<decltype(value.input_raw_contact), 89>::call;
  value.render_busy = &AppFixtureUnexpected<decltype(value.render_busy), 90>::call;
  value.file_open_read = &AppFixtureUnexpected<decltype(value.file_open_read), 91>::call;
  value.file_open_write = &AppFixtureUnexpected<decltype(value.file_open_write), 92>::call;
  value.file_read = &AppFixtureUnexpected<decltype(value.file_read), 93>::call;
  value.file_write = &AppFixtureUnexpected<decltype(value.file_write), 94>::call;
  value.file_close = &AppFixtureUnexpected<decltype(value.file_close), 95>::call;
  value.path_remove = &AppFixtureUnexpected<decltype(value.path_remove), 96>::call;
  value.path_rename = &AppFixtureUnexpected<decltype(value.path_rename), 97>::call;
  value.path_mkdir = &AppFixtureUnexpected<decltype(value.path_mkdir), 98>::call;
  value.native_path_hash = &AppFixtureUnexpected<decltype(value.native_path_hash), 99>::call;
  value.heap_snapshot = &AppFixtureUnexpected<decltype(value.heap_snapshot), 100>::call;
  value.radio_status = &AppFixtureUnexpected<decltype(value.radio_status), 101>::call;
  value.radio_before_build = &AppFixtureUnexpected<decltype(value.radio_before_build), 102>::call;
  value.radio_settle_start = &AppFixtureUnexpected<decltype(value.radio_settle_start), 103>::call;
  value.radio_holds_heap = &AppFixtureUnexpected<decltype(value.radio_holds_heap), 104>::call;
  value.radio_after_paint = &AppFixtureUnexpected<decltype(value.radio_after_paint), 105>::call;
  value.radio_switch_off = &AppFixtureUnexpected<decltype(value.radio_switch_off), 106>::call;
  value.radio_request_connect = &AppFixtureUnexpected<decltype(value.radio_request_connect), 107>::call;
  value.trusted_now = &AppFixtureUnexpected<decltype(value.trusted_now), 108>::call;
  value.trusted_sync = &AppFixtureUnexpected<decltype(value.trusted_sync), 109>::call;
  value.wifi_connected = &AppFixtureUnexpected<decltype(value.wifi_connected), 110>::call;
  value.wifi_disconnect = &AppFixtureUnexpected<decltype(value.wifi_disconnect), 111>::call;
  value.restart_reader = &AppFixtureUnexpected<decltype(value.restart_reader), 112>::call;
  value.child_text_settings = &AppFixtureUnexpected<decltype(value.child_text_settings), 116>::call;
  value.child_selection = &AppFixtureUnexpected<decltype(value.child_selection), 119>::call;
  value.child_wifi = &AppFixtureUnexpected<decltype(value.child_wifi), 123>::call;
  value.child_sync = &AppFixtureUnexpected<decltype(value.child_sync), 124>::call;
  value.popup_open = &AppFixtureUnexpected<decltype(value.popup_open), 132>::call;
  value.popup_close = &AppFixtureUnexpected<decltype(value.popup_close), 133>::call;
  value.popup_active = &AppFixtureUnexpected<decltype(value.popup_active), 134>::call;
  value.popup_show = &AppFixtureUnexpected<decltype(value.popup_show), 135>::call;
  value.popup_dismiss = &AppFixtureUnexpected<decltype(value.popup_dismiss), 136>::call;
  value.popup_input = &AppFixtureUnexpected<decltype(value.popup_input), 137>::call;
  value.popup_paint = &AppFixtureUnexpected<decltype(value.popup_paint), 138>::call;
  value.popup_process_render = &AppFixtureUnexpected<decltype(value.popup_process_render), 139>::call;
  value.end_open = &AppFixtureUnexpected<decltype(value.end_open), 140>::call;
  value.end_close = &AppFixtureUnexpected<decltype(value.end_close), 141>::call;
  value.end_load = &AppFixtureUnexpected<decltype(value.end_load), 142>::call;
  value.end_menu_active = &AppFixtureUnexpected<decltype(value.end_menu_active), 143>::call;
  value.end_input = &AppFixtureUnexpected<decltype(value.end_input), 144>::call;
  value.end_paint = &AppFixtureUnexpected<decltype(value.end_paint), 145>::call;
  value.recents_remove = &AppFixtureUnexpected<decltype(value.recents_remove), 163>::call;
  value.recents_add = &AppFixtureUnexpected<decltype(value.recents_add), 164>::call;
  value.recents_update_path = &AppFixtureUnexpected<decltype(value.recents_update_path), 165>::call;
  value.state_open_path = &AppFixtureUnexpected<decltype(value.state_open_path), 166>::call;
  value.state_set_open_path = &AppFixtureUnexpected<decltype(value.state_set_open_path), 167>::call;
  value.state_reset_reader_count = &AppFixtureUnexpected<decltype(value.state_reset_reader_count), 168>::call;
  value.state_save = &AppFixtureUnexpected<decltype(value.state_save), 169>::call;
  value.has_sync_credentials = &AppFixtureUnexpected<decltype(value.has_sync_credentials), 170>::call;
  value.has_exit_subscriber = &AppFixtureUnexpected<decltype(value.has_exit_subscriber), 171>::call;
  value.subscribers = &AppFixtureUnexpected<decltype(value.subscribers), 172>::call;
  value.document_id = &AppFixtureUnexpected<decltype(value.document_id), 173>::call;
  value.emit_open = &AppFixtureUnexpected<decltype(value.emit_open), 174>::call;
  value.emit_exit = &AppFixtureUnexpected<decltype(value.emit_exit), 175>::call;
  value.emit_session = &AppFixtureUnexpected<decltype(value.emit_session), 176>::call;
  value.log = &AppFixtureUnexpected<decltype(value.log), 177>::call;
  value.font_text_advance = &AppFixtureUnexpected<decltype(value.font_text_advance), 182>::call;
  value.log_enabled = &AppFixtureUnexpected<decltype(value.log_enabled), 183>::call;
  value.input_snapshot = &AppFixtureUnexpected<decltype(value.input_snapshot), 185>::call;
  value.cache_lock = &AppFixtureUnexpected<decltype(value.cache_lock), 187>::call;
  value.cache_unlock = &AppFixtureUnexpected<decltype(value.cache_unlock), 188>::call;
  value.scratch_claim = &AppFixtureUnexpected<decltype(value.scratch_claim), 189>::call;
  value.scratch_release = &AppFixtureUnexpected<decltype(value.scratch_release), 190>::call;
  value.inflate_oom_log = &AppFixtureUnexpected<decltype(value.inflate_oom_log), 191>::call;
  value.build_metrics = &AppFixtureUnexpected<decltype(value.build_metrics), 166>::call;
  value.build_allocator = &AppFixtureUnexpected<decltype(value.build_allocator), 167>::call;
  value.font_variant = &AppFixtureUnexpected<decltype(value.font_variant), 168>::call;
  value.font_line_height = &AppFixtureUnexpected<decltype(value.font_line_height), 169>::call;
  value.font_ready = &AppFixtureUnexpected<decltype(value.font_ready), 170>::call;
  value.font_codepoint = &AppFixtureUnexpected<decltype(value.font_codepoint), 171>::call;
  value.hyphen_language = &AppFixtureUnexpected<decltype(value.hyphen_language), 172>::call;
  value.file_position = &AppFixtureUnexpected<decltype(value.file_position), 173>::call;
  value.file_flush = &AppFixtureUnexpected<decltype(value.file_flush), 174>::call;
  value.framebuffer_lend = &AppFixtureUnexpected<decltype(value.framebuffer_lend), 178>::call;
  value.framebuffer_restore = &AppFixtureUnexpected<decltype(value.framebuffer_restore), 179>::call;
  value.font_ascent = &AppFixtureUnexpected<decltype(value.font_ascent), 166>::call;
  value.render_physical_query = [](uint8_t query) -> uint32_t {
    if (query == XP_EPUB_RENDER_IS_UC8253) return 0;
    return AppFixtureUnexpected<decltype(value.render_physical_query), 166>::call(query);
  };
  value.render_physical_operation = &AppFixtureUnexpected<decltype(value.render_physical_operation), 166>::call;
  value.image_read_window = &AppFixtureUnexpected<decltype(value.image_read_window), 166>::call;
  value.display_source = &AppFixtureUnexpected<decltype(value.display_source), 166>::call;
  value.framebuffer_view = &AppFixtureUnexpected<decltype(value.framebuffer_view), 166>::call;
  value.child_list_theme = &AppFixtureUnexpected<decltype(value.child_list_theme), 166>::call;
  value.child_utility_layout = &AppFixtureUnexpected<decltype(value.child_utility_layout), 166>::call;
  value.child_header = &AppFixtureUnexpected<decltype(value.child_header), 166>::call;
  value.child_utility_footer = &AppFixtureUnexpected<decltype(value.child_utility_footer), 166>::call;
  value.child_qr_draw = &AppFixtureUnexpected<decltype(value.child_qr_draw), 166>::call;
  value.child_toolbar_icon = &AppFixtureUnexpected<decltype(value.child_toolbar_icon), 166>::call;
  value.child_clear_fonts = &AppFixtureUnexpected<decltype(value.child_clear_fonts), 166>::call;
  value.child_prewarm_rows = &AppFixtureUnexpected<decltype(value.child_prewarm_rows), 166>::call;
  value.child_lookup_init = &AppFixtureUnexpected<decltype(value.child_lookup_init), 163>::call;
  value.child_lookup_drop = &AppFixtureUnexpected<decltype(value.child_lookup_drop), 164>::call;
  value.child_lookup_open = &AppFixtureUnexpected<decltype(value.child_lookup_open), 165>::call;
  value.child_lookup_index = &AppFixtureUnexpected<decltype(value.child_lookup_index), 166>::call;
  value.child_lookup_find = &AppFixtureUnexpected<decltype(value.child_lookup_find), 167>::call;
  value.child_lookup_discard = &AppFixtureUnexpected<decltype(value.child_lookup_discard), 168>::call;
  value.child_definition_payload_lookup =
      &AppFixtureUnexpected<decltype(value.child_definition_payload_lookup), 300>::call;
  value.child_definition_payload_plain =
      &AppFixtureUnexpected<decltype(value.child_definition_payload_plain), 301>::call;
  value.child_definition_payload_native =
      &AppFixtureUnexpected<decltype(value.child_definition_payload_native), 302>::call;
  value.child_definition_payload_drop = &AppFixtureUnexpected<decltype(value.child_definition_payload_drop), 303>::call;
  value.child_definition_heap = &AppFixtureUnexpected<decltype(value.child_definition_heap), 304>::call;
  value.child_definition_payload_prepare =
      &AppFixtureUnexpected<decltype(value.child_definition_payload_prepare), 305>::call;
  value.child_definition_payload_release =
      &AppFixtureUnexpected<decltype(value.child_definition_payload_release), 306>::call;
  value.child_definition_payload_find = &AppFixtureUnexpected<decltype(value.child_definition_payload_find), 307>::call;
  value.child_definition_payload_commit =
      &AppFixtureUnexpected<decltype(value.child_definition_payload_commit), 308>::call;
  value.child_definition_selection_build =
      &AppFixtureUnexpected<decltype(value.child_definition_selection_build), 309>::call;
  value.child_definition_selection_child =
      &AppFixtureUnexpected<decltype(value.child_definition_selection_child), 310>::call;
  value.child_definition_selection_release =
      &AppFixtureUnexpected<decltype(value.child_definition_selection_release), 311>::call;
  value.child_definition_layout = &AppFixtureUnexpected<decltype(value.child_definition_layout), 312>::call;
  value.child_definition_draw_header = &AppFixtureUnexpected<decltype(value.child_definition_draw_header), 313>::call;
  value.child_definition_draw_body = &AppFixtureUnexpected<decltype(value.child_definition_draw_body), 314>::call;
  value.child_directional_hints = &AppFixtureUnexpected<decltype(value.child_directional_hints), 172>::call;
  value.child_dictionary_popup_layout = &AppFixtureUnexpected<decltype(value.child_dictionary_popup_layout), 173>::call;
  value.child_wait_paint = &AppFixtureUnexpected<decltype(value.child_wait_paint), 174>::call;
  return value;
}

inline XpAppLegacy unexpectedAppLegacy() {
  auto value = appTestLegacy();
  static_assert(sizeof(XpAppLegacy) == 14 * sizeof(void (*)()));
  value.create = &AppFixtureUnexpected<decltype(value.create), 1000>::call;
  value.destroy = &AppFixtureUnexpected<decltype(value.destroy), 1001>::call;
  value.enter = &AppFixtureUnexpected<decltype(value.enter), 1002>::call;
  value.loop = &AppFixtureUnexpected<decltype(value.loop), 1003>::call;
  value.exit = &AppFixtureUnexpected<decltype(value.exit), 1004>::call;
  value.render = &AppFixtureUnexpected<decltype(value.render), 1005>::call;
  value.facts = &AppFixtureUnexpected<decltype(value.facts), 1006>::call;
  value.with_result = &AppFixtureUnexpected<decltype(value.with_result), 1007>::call;
  value.deliver_result = &AppFixtureUnexpected<decltype(value.deliver_result), 1008>::call;
  value.prepare_sleep = &AppFixtureUnexpected<decltype(value.prepare_sleep), 1009>::call;
  value.home_gesture = &AppFixtureUnexpected<decltype(value.home_gesture), 1010>::call;
  value.forced_refresh = &AppFixtureUnexpected<decltype(value.forced_refresh), 1011>::call;
  value.reader_turn = &AppFixtureUnexpected<decltype(value.reader_turn), 1012>::call;
  value.screenshot_info = &AppFixtureUnexpected<decltype(value.screenshot_info), 1013>::call;
  return value;
}

inline XpAppResources unexpectedAppResources() {
  auto value = appTestResources();
  static_assert(sizeof(XpAppResources) == 46 * sizeof(void (*)()) + sizeof(void*));
  value.settings_snapshot = &AppFixtureUnexpected<decltype(value.settings_snapshot), 87>::call;
  value.recents_visit = &AppFixtureUnexpected<decltype(value.recents_visit), 2001>::call;
  value.recent_missing = &AppFixtureUnexpected<decltype(value.recent_missing), 2002>::call;
  value.recent_update = &AppFixtureUnexpected<decltype(value.recent_update), 2003>::call;
  value.opds_count = &AppFixtureUnexpected<decltype(value.opds_count), 2004>::call;
  value.xtc_storage = &AppFixtureUnexpected<decltype(value.xtc_storage), 32>::call;
  value.library_open = &AppFixtureUnexpected<decltype(value.library_open), 2006>::call;
  value.library_count = &AppFixtureUnexpected<decltype(value.library_count), 2007>::call;
  value.library_row = &AppFixtureUnexpected<decltype(value.library_row), 2008>::call;
  value.library_close = &AppFixtureUnexpected<decltype(value.library_close), 2009>::call;
  value.library_rebuild = &AppFixtureUnexpected<decltype(value.library_rebuild), 2010>::call;
  value.book_open = &AppFixtureUnexpected<decltype(value.book_open), 15>::call;
  value.book_cache = &AppFixtureUnexpected<decltype(value.book_cache), 2012>::call;
  value.book_load = &AppFixtureUnexpected<decltype(value.book_load), 16>::call;
  value.book_generate_thumb = &AppFixtureUnexpected<decltype(value.book_generate_thumb), 2014>::call;
  value.book_generate_thumb_from_source =
      &AppFixtureUnexpected<decltype(value.book_generate_thumb_from_source), 2015>::call;
  value.book_close = &AppFixtureUnexpected<decltype(value.book_close), 17>::call;
  value.path_exists = &AppFixtureUnexpected<decltype(value.path_exists), 2017>::call;
  value.thumbnail_path = &AppFixtureUnexpected<decltype(value.thumbnail_path), 2018>::call;
  value.bitmap_open = &AppFixtureUnexpected<decltype(value.bitmap_open), 2019>::call;
  value.bitmap_info = &AppFixtureUnexpected<decltype(value.bitmap_info), 2020>::call;
  value.bitmap_draw = &AppFixtureUnexpected<decltype(value.bitmap_draw), 2021>::call;
  value.bitmap_close = &AppFixtureUnexpected<decltype(value.bitmap_close), 2022>::call;
  value.theme_snapshot = &AppFixtureUnexpected<decltype(value.theme_snapshot), 2023>::call;
  value.translate = &AppFixtureUnexpected<decltype(value.translate), 2024>::call;
  value.header_draw = &AppFixtureUnexpected<decltype(value.header_draw), 2025>::call;
  value.footer_draw = &AppFixtureUnexpected<decltype(value.footer_draw), 2026>::call;
  value.placeholder_draw = &AppFixtureUnexpected<decltype(value.placeholder_draw), 2027>::call;
  value.popup_draw = &AppFixtureUnexpected<decltype(value.popup_draw), 2028>::call;
  value.popup_progress = &AppFixtureUnexpected<decltype(value.popup_progress), 2029>::call;
  value.icon_draw = &AppFixtureUnexpected<decltype(value.icon_draw), 2030>::call;
  value.text_draw = &AppFixtureUnexpected<decltype(value.text_draw), 2031>::call;
  value.text_width = &AppFixtureUnexpected<decltype(value.text_width), 2032>::call;
  value.line_height = &AppFixtureUnexpected<decltype(value.line_height), 2033>::call;
  value.text_wrap = &AppFixtureUnexpected<decltype(value.text_wrap), 2034>::call;
  value.text_truncate = &AppFixtureUnexpected<decltype(value.text_truncate), 2035>::call;
  value.text_box_height = &AppFixtureUnexpected<decltype(value.text_box_height), 2036>::call;
  value.region_size = &AppFixtureUnexpected<decltype(value.region_size), 2037>::call;
  value.region_read = &AppFixtureUnexpected<decltype(value.region_read), 2038>::call;
  value.region_write = &AppFixtureUnexpected<decltype(value.region_write), 2039>::call;
  value.rounded_mask = &AppFixtureUnexpected<decltype(value.rounded_mask), 2040>::call;
  value.polygon_draw = &AppFixtureUnexpected<decltype(value.polygon_draw), 2041>::call;
  value.paint_scene = &AppFixtureUnexpected<decltype(value.paint_scene), 2042>::call;
  value.refresh = &AppFixtureUnexpected<decltype(value.refresh), 2043>::call;
  value.buffer_allocate = &AppFixtureUnexpected<decltype(value.buffer_allocate), 2044>::call;
  value.buffer_release = &AppFixtureUnexpected<decltype(value.buffer_release), 2045>::call;
  return value;
}

inline XpAppRuntime unexpectedAppRuntime() {
  auto value = appTestRuntime();
  static_assert(sizeof(XpAppRuntime) == 34 * sizeof(void (*)()));
  value.render_owned_by_current_task_retire_p18 = []() -> uint8_t { return 0; };
  value.input_mapped_snapshot = &AppFixtureUnexpected<decltype(value.input_mapped_snapshot), 3000>::call;
  value.input_shared_power_mode = &AppFixtureUnexpected<decltype(value.input_shared_power_mode), 3001>::call;
  value.input_power_confirm = &AppFixtureUnexpected<decltype(value.input_power_confirm), 3002>::call;
  value.input_remote_click = &AppFixtureUnexpected<decltype(value.input_remote_click), 3003>::call;
  value.loop_settings = &AppFixtureUnexpected<decltype(value.loop_settings), 3004>::call;
  value.display_geometry = &AppFixtureUnexpected<decltype(value.display_geometry), 3005>::call;
  value.header_back_clear = &AppFixtureUnexpected<decltype(value.header_back_clear), 3006>::call;
  value.now_ms = &AppFixtureUnexpected<decltype(value.now_ms), 3007>::call;
  value.delay_ms = &AppFixtureUnexpected<decltype(value.delay_ms), 3008>::call;
  value.idle_wait = &AppFixtureUnexpected<decltype(value.idle_wait), 3009>::call;
  value.yield_task = &AppFixtureUnexpected<decltype(value.yield_task), 3010>::call;
  value.power_saving = &AppFixtureUnexpected<decltype(value.power_saving), 3011>::call;
  value.tilt_update = &AppFixtureUnexpected<decltype(value.tilt_update), 3012>::call;
  value.battery_capacity_step = &AppFixtureUnexpected<decltype(value.battery_capacity_step), 3013>::call;
  value.fading_fix = &AppFixtureUnexpected<decltype(value.fading_fix), 3014>::call;
  value.memory_diagnostic = &AppFixtureUnexpected<decltype(value.memory_diagnostic), 3015>::call;
  value.console_service = &AppFixtureUnexpected<decltype(value.console_service), 3016>::call;
  value.screenshot = &AppFixtureUnexpected<decltype(value.screenshot), 3017>::call;
  value.touch_feedback = &AppFixtureUnexpected<decltype(value.touch_feedback), 3018>::call;
  value.frontlight_present = &AppFixtureUnexpected<decltype(value.frontlight_present), 3019>::call;
  value.frontlight_state = &AppFixtureUnexpected<decltype(value.frontlight_state), 3020>::call;
  value.frontlight_set = &AppFixtureUnexpected<decltype(value.frontlight_set), 3021>::call;
  value.settings_save = &AppFixtureUnexpected<decltype(value.settings_save), 96>::call;
  value.ble_tick = &AppFixtureUnexpected<decltype(value.ble_tick), 3023>::call;
  value.ble_before_screen_change = &AppFixtureUnexpected<decltype(value.ble_before_screen_change), 3024>::call;
  value.sleep_enter = &AppFixtureUnexpected<decltype(value.sleep_enter), 3025>::call;
  value.diagnostic = &AppFixtureUnexpected<decltype(value.diagnostic), 3026>::call;
  value.render_lock = &AppFixtureUnexpected<decltype(value.render_lock), 3027>::call;
  value.render_try_lock = &AppFixtureUnexpected<decltype(value.render_try_lock), 3028>::call;
  value.render_unlock = &AppFixtureUnexpected<decltype(value.render_unlock), 3029>::call;
  value.model_lock = &AppFixtureUnexpected<decltype(value.model_lock), 3030>::call;
  value.model_unlock = &AppFixtureUnexpected<decltype(value.model_unlock), 3031>::call;
  value.notify_render = &AppFixtureUnexpected<decltype(value.notify_render), 3032>::call;
  return value;
}
