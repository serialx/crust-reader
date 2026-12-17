#pragma once
#include <xp_epub_session.h>

#include <cassert>
#include <cstdlib>

#include "epub_fixture_abi.h"
#include "legacy_book_fixture.h"

struct XpEpubTestOverlaySeed {
  void* native;
  void* book;
  void* section;
  void* toolbar;
  void* popup;
  int32_t focus;
  int32_t index;
  int32_t counter;
  uint8_t overlay;
  uint8_t cursor;
  uint8_t hold;
  uint8_t stored;
  uint8_t stale;
  uint8_t failed;
  void* context;
  void (*home_reset)(void*);
  int32_t (*current_toc)(void*);
  void (*build_more)(void*);
  void (*paint)(void*);
  void (*push)(void*);
  void (*a4)(void*, uint8_t);
  void (*xteink)(void*, uint8_t);
  void (*settle)(void*);
  void (*discard)(void*);
  void (*update)(void*);
};
struct XpEpubTestOverlayObservation {
  int32_t focus;
  int32_t index;
  int32_t counter;
  uint8_t overlay;
  uint8_t cursor;
  uint8_t hold;
  uint8_t stored;
  uint8_t toolbar;
  uint8_t failed;
  uint8_t dense;
};
extern "C" {
void* xp_epub_test_overlay_create_legacy_book(const XpEpubTestOverlaySeed*, const XpEpubLeaves*, const XpAppRuntime*,
                                              const XpAppResources*, const XpEpubLegacyBookServices*);
void xp_epub_test_overlay_observe(void*, XpEpubTestOverlayObservation*);
void xp_epub_test_overlay_open(void*, uint8_t);
void xp_epub_test_overlay_close(void*);
void xp_epub_test_overlay_destroy(void*);
}

template <typename Signature>
struct OverlayUnexpected;
template <typename Result, typename... Args>
struct OverlayUnexpected<Result (*)(Args...)> {
  static Result call(Args...) {
    assert(false && "unexpected overlay resource");
    std::abort();
  }
};

inline XpAppResources overlayUnexpectedResources() {
  XpAppResources table{};
  static_assert(sizeof(XpAppResources) == 46 * sizeof(void (*)()) + sizeof(void*));
  table.settings_snapshot = &OverlayUnexpected<decltype(table.settings_snapshot)>::call;
  table.recents_visit = &OverlayUnexpected<decltype(table.recents_visit)>::call;
  table.recent_missing = &OverlayUnexpected<decltype(table.recent_missing)>::call;
  table.recent_update = &OverlayUnexpected<decltype(table.recent_update)>::call;
  table.opds_count = &OverlayUnexpected<decltype(table.opds_count)>::call;
  table.xtc_storage = &OverlayUnexpected<decltype(table.xtc_storage)>::call;
  table.library_open = &OverlayUnexpected<decltype(table.library_open)>::call;
  table.library_count = &OverlayUnexpected<decltype(table.library_count)>::call;
  table.library_row = &OverlayUnexpected<decltype(table.library_row)>::call;
  table.library_close = &OverlayUnexpected<decltype(table.library_close)>::call;
  table.library_rebuild = &OverlayUnexpected<decltype(table.library_rebuild)>::call;
  table.book_open = &OverlayUnexpected<decltype(table.book_open)>::call;
  table.book_cache = &OverlayUnexpected<decltype(table.book_cache)>::call;
  table.book_load = &OverlayUnexpected<decltype(table.book_load)>::call;
  table.book_generate_thumb = &OverlayUnexpected<decltype(table.book_generate_thumb)>::call;
  table.book_generate_thumb_from_source = &OverlayUnexpected<decltype(table.book_generate_thumb_from_source)>::call;
  table.book_close = &OverlayUnexpected<decltype(table.book_close)>::call;
  table.path_exists = &OverlayUnexpected<decltype(table.path_exists)>::call;
  table.thumbnail_path = &OverlayUnexpected<decltype(table.thumbnail_path)>::call;
  table.bitmap_open = &OverlayUnexpected<decltype(table.bitmap_open)>::call;
  table.bitmap_info = &OverlayUnexpected<decltype(table.bitmap_info)>::call;
  table.bitmap_draw = &OverlayUnexpected<decltype(table.bitmap_draw)>::call;
  table.bitmap_close = &OverlayUnexpected<decltype(table.bitmap_close)>::call;
  table.theme_snapshot = &OverlayUnexpected<decltype(table.theme_snapshot)>::call;
  table.translate = &OverlayUnexpected<decltype(table.translate)>::call;
  table.header_draw = &OverlayUnexpected<decltype(table.header_draw)>::call;
  table.footer_draw = &OverlayUnexpected<decltype(table.footer_draw)>::call;
  table.placeholder_draw = &OverlayUnexpected<decltype(table.placeholder_draw)>::call;
  table.popup_draw = &OverlayUnexpected<decltype(table.popup_draw)>::call;
  table.popup_progress = &OverlayUnexpected<decltype(table.popup_progress)>::call;
  table.icon_draw = &OverlayUnexpected<decltype(table.icon_draw)>::call;
  table.text_draw = &OverlayUnexpected<decltype(table.text_draw)>::call;
  table.text_width = &OverlayUnexpected<decltype(table.text_width)>::call;
  table.line_height = &OverlayUnexpected<decltype(table.line_height)>::call;
  table.text_wrap = &OverlayUnexpected<decltype(table.text_wrap)>::call;
  table.text_truncate = &OverlayUnexpected<decltype(table.text_truncate)>::call;
  table.text_box_height = &OverlayUnexpected<decltype(table.text_box_height)>::call;
  table.region_size = &OverlayUnexpected<decltype(table.region_size)>::call;
  table.region_read = &OverlayUnexpected<decltype(table.region_read)>::call;
  table.region_write = &OverlayUnexpected<decltype(table.region_write)>::call;
  table.rounded_mask = &OverlayUnexpected<decltype(table.rounded_mask)>::call;
  table.polygon_draw = &OverlayUnexpected<decltype(table.polygon_draw)>::call;
  table.paint_scene = &OverlayUnexpected<decltype(table.paint_scene)>::call;
  table.refresh = &OverlayUnexpected<decltype(table.refresh)>::call;
  table.buffer_allocate = &OverlayUnexpected<decltype(table.buffer_allocate)>::call;
  table.buffer_release = &OverlayUnexpected<decltype(table.buffer_release)>::call;
  return table;
}

inline XpAppRuntime overlayUnexpectedRuntime() {
  XpAppRuntime table{};
  static_assert(sizeof(XpAppRuntime) == 34 * sizeof(void (*)()));
  table.render_owned_by_current_task_retire_p18 = []() -> uint8_t { return 0; };
  table.input_mapped_snapshot = &OverlayUnexpected<decltype(table.input_mapped_snapshot)>::call;
  table.input_shared_power_mode = &OverlayUnexpected<decltype(table.input_shared_power_mode)>::call;
  table.input_power_confirm = &OverlayUnexpected<decltype(table.input_power_confirm)>::call;
  table.input_remote_click = &OverlayUnexpected<decltype(table.input_remote_click)>::call;
  table.loop_settings = &OverlayUnexpected<decltype(table.loop_settings)>::call;
  table.display_geometry = &OverlayUnexpected<decltype(table.display_geometry)>::call;
  table.header_back_clear = &OverlayUnexpected<decltype(table.header_back_clear)>::call;
  table.now_ms = &OverlayUnexpected<decltype(table.now_ms)>::call;
  table.delay_ms = &OverlayUnexpected<decltype(table.delay_ms)>::call;
  table.idle_wait = &OverlayUnexpected<decltype(table.idle_wait)>::call;
  table.yield_task = &OverlayUnexpected<decltype(table.yield_task)>::call;
  table.power_saving = &OverlayUnexpected<decltype(table.power_saving)>::call;
  table.tilt_update = &OverlayUnexpected<decltype(table.tilt_update)>::call;
  table.battery_capacity_step = &OverlayUnexpected<decltype(table.battery_capacity_step)>::call;
  table.fading_fix = &OverlayUnexpected<decltype(table.fading_fix)>::call;
  table.memory_diagnostic = &OverlayUnexpected<decltype(table.memory_diagnostic)>::call;
  table.console_service = &OverlayUnexpected<decltype(table.console_service)>::call;
  table.screenshot = &OverlayUnexpected<decltype(table.screenshot)>::call;
  table.touch_feedback = &OverlayUnexpected<decltype(table.touch_feedback)>::call;
  table.frontlight_present = &OverlayUnexpected<decltype(table.frontlight_present)>::call;
  table.frontlight_state = &OverlayUnexpected<decltype(table.frontlight_state)>::call;
  table.frontlight_set = &OverlayUnexpected<decltype(table.frontlight_set)>::call;
  table.settings_save = &OverlayUnexpected<decltype(table.settings_save)>::call;
  table.ble_tick = &OverlayUnexpected<decltype(table.ble_tick)>::call;
  table.ble_before_screen_change = &OverlayUnexpected<decltype(table.ble_before_screen_change)>::call;
  table.sleep_enter = &OverlayUnexpected<decltype(table.sleep_enter)>::call;
  table.diagnostic = &OverlayUnexpected<decltype(table.diagnostic)>::call;
  table.render_lock = &OverlayUnexpected<decltype(table.render_lock)>::call;
  table.render_try_lock = &OverlayUnexpected<decltype(table.render_try_lock)>::call;
  table.render_unlock = &OverlayUnexpected<decltype(table.render_unlock)>::call;
  table.model_lock = &OverlayUnexpected<decltype(table.model_lock)>::call;
  table.model_unlock = &OverlayUnexpected<decltype(table.model_unlock)>::call;
  table.notify_render = &OverlayUnexpected<decltype(table.notify_render)>::call;
  return table;
}

inline XpEpubLeaves overlayUnexpectedLeaves() {
  XpEpubLeaves table{};
  static_assert(sizeof(XpEpubLeaves) == xpTestEpubLeafCount * sizeof(void (*)()));
  table.render_margins = &OverlayUnexpected<decltype(table.render_margins)>::call;
  table.render_geometry = &OverlayUnexpected<decltype(table.render_geometry)>::call;
  table.render_restore_bw = &OverlayUnexpected<decltype(table.render_restore_bw)>::call;
  table.render_discard_bw = &OverlayUnexpected<decltype(table.render_discard_bw)>::call;
  table.render_orientation = &OverlayUnexpected<decltype(table.render_orientation)>::call;
  table.loan_count = &OverlayUnexpected<decltype(table.loan_count)>::call;
  table.storage_read_release = &OverlayUnexpected<decltype(table.storage_read_release)>::call;
  table.paint_dither = &OverlayUnexpected<decltype(table.paint_dither)>::call;
  table.paint_pixel = &OverlayUnexpected<decltype(table.paint_pixel)>::call;
  table.paint_status = &OverlayUnexpected<decltype(table.paint_status)>::call;
  table.fonts_ensure_loaded = &OverlayUnexpected<decltype(table.fonts_ensure_loaded)>::call;
  table.fonts_release_caches = &OverlayUnexpected<decltype(table.fonts_release_caches)>::call;
  table.fonts_prewarm_begin = &OverlayUnexpected<decltype(table.fonts_prewarm_begin)>::call;
  table.fonts_prewarm_finish_scan = &OverlayUnexpected<decltype(table.fonts_prewarm_finish_scan)>::call;
  table.fonts_prewarm_drop = &OverlayUnexpected<decltype(table.fonts_prewarm_drop)>::call;
  table.fonts_take_corrupt_notice = &OverlayUnexpected<decltype(table.fonts_take_corrupt_notice)>::call;
#ifndef XP_SD_FONT_CATALOG
  table.font_sizes = &OverlayUnexpected<decltype(table.font_sizes)>::call;
#endif
  table.settings_snapshot = &OverlayUnexpected<decltype(table.settings_snapshot)>::call;
  table.settings_render_spec = &OverlayUnexpected<decltype(table.settings_render_spec)>::call;
  table.settings_orientation = &OverlayUnexpected<decltype(table.settings_orientation)>::call;
  table.settings_font_size = &OverlayUnexpected<decltype(table.settings_font_size)>::call;
  table.settings_line_spacing = &OverlayUnexpected<decltype(table.settings_line_spacing)>::call;
  table.settings_alignment = &OverlayUnexpected<decltype(table.settings_alignment)>::call;
  table.settings_focus_reading = &OverlayUnexpected<decltype(table.settings_focus_reading)>::call;
  table.settings_inversion = &OverlayUnexpected<decltype(table.settings_inversion)>::call;
  table.settings_ble_enabled = &OverlayUnexpected<decltype(table.settings_ble_enabled)>::call;
  table.settings_save = &OverlayUnexpected<decltype(table.settings_save)>::call;
  table.input_services = &OverlayUnexpected<decltype(table.input_services)>::call;
  table.input_facts = &OverlayUnexpected<decltype(table.input_facts)>::call;
  table.input_pressed = &OverlayUnexpected<decltype(table.input_pressed)>::call;
  table.input_screen_point = &OverlayUnexpected<decltype(table.input_screen_point)>::call;
  table.input_screen_tap = &OverlayUnexpected<decltype(table.input_screen_tap)>::call;
  table.input_raw_contact = &OverlayUnexpected<decltype(table.input_raw_contact)>::call;
  table.render_busy = &OverlayUnexpected<decltype(table.render_busy)>::call;
  table.file_open_read = &OverlayUnexpected<decltype(table.file_open_read)>::call;
  table.file_open_write = &OverlayUnexpected<decltype(table.file_open_write)>::call;
  table.file_read = &OverlayUnexpected<decltype(table.file_read)>::call;
  table.file_write = &OverlayUnexpected<decltype(table.file_write)>::call;
  table.file_close = &OverlayUnexpected<decltype(table.file_close)>::call;
  table.path_remove = &OverlayUnexpected<decltype(table.path_remove)>::call;
  table.path_rename = &OverlayUnexpected<decltype(table.path_rename)>::call;
  table.path_mkdir = &OverlayUnexpected<decltype(table.path_mkdir)>::call;
  table.native_path_hash = &OverlayUnexpected<decltype(table.native_path_hash)>::call;
  table.heap_snapshot = &OverlayUnexpected<decltype(table.heap_snapshot)>::call;
  table.radio_status = &OverlayUnexpected<decltype(table.radio_status)>::call;
  table.radio_before_build = &OverlayUnexpected<decltype(table.radio_before_build)>::call;
  table.radio_settle_start = &OverlayUnexpected<decltype(table.radio_settle_start)>::call;
  table.radio_holds_heap = &OverlayUnexpected<decltype(table.radio_holds_heap)>::call;
  table.radio_after_paint = &OverlayUnexpected<decltype(table.radio_after_paint)>::call;
  table.radio_switch_off = &OverlayUnexpected<decltype(table.radio_switch_off)>::call;
  table.radio_request_connect = &OverlayUnexpected<decltype(table.radio_request_connect)>::call;
  table.trusted_now = &OverlayUnexpected<decltype(table.trusted_now)>::call;
  table.trusted_sync = &OverlayUnexpected<decltype(table.trusted_sync)>::call;
  table.wifi_connected = &OverlayUnexpected<decltype(table.wifi_connected)>::call;
  table.wifi_disconnect = &OverlayUnexpected<decltype(table.wifi_disconnect)>::call;
  table.restart_reader = &OverlayUnexpected<decltype(table.restart_reader)>::call;
  table.child_text_settings = &OverlayUnexpected<decltype(table.child_text_settings)>::call;
  table.child_selection = &OverlayUnexpected<decltype(table.child_selection)>::call;
  table.child_wifi = &OverlayUnexpected<decltype(table.child_wifi)>::call;
  table.child_sync = &OverlayUnexpected<decltype(table.child_sync)>::call;
  table.popup_open = &OverlayUnexpected<decltype(table.popup_open)>::call;
  table.popup_close = &OverlayUnexpected<decltype(table.popup_close)>::call;
  table.popup_active = &OverlayUnexpected<decltype(table.popup_active)>::call;
  table.popup_show = &OverlayUnexpected<decltype(table.popup_show)>::call;
  table.popup_dismiss = &OverlayUnexpected<decltype(table.popup_dismiss)>::call;
  table.popup_input = &OverlayUnexpected<decltype(table.popup_input)>::call;
  table.popup_paint = &OverlayUnexpected<decltype(table.popup_paint)>::call;
  table.popup_process_render = &OverlayUnexpected<decltype(table.popup_process_render)>::call;
  table.end_open = &OverlayUnexpected<decltype(table.end_open)>::call;
  table.end_close = &OverlayUnexpected<decltype(table.end_close)>::call;
  table.end_load = &OverlayUnexpected<decltype(table.end_load)>::call;
  table.end_menu_active = &OverlayUnexpected<decltype(table.end_menu_active)>::call;
  table.end_input = &OverlayUnexpected<decltype(table.end_input)>::call;
  table.end_paint = &OverlayUnexpected<decltype(table.end_paint)>::call;
  table.recents_remove = &OverlayUnexpected<decltype(table.recents_remove)>::call;
  table.recents_add = &OverlayUnexpected<decltype(table.recents_add)>::call;
  table.recents_update_path = &OverlayUnexpected<decltype(table.recents_update_path)>::call;
  table.state_open_path = &OverlayUnexpected<decltype(table.state_open_path)>::call;
  table.state_set_open_path = &OverlayUnexpected<decltype(table.state_set_open_path)>::call;
  table.state_reset_reader_count = &OverlayUnexpected<decltype(table.state_reset_reader_count)>::call;
  table.state_save = &OverlayUnexpected<decltype(table.state_save)>::call;
  table.has_sync_credentials = &OverlayUnexpected<decltype(table.has_sync_credentials)>::call;
  table.has_exit_subscriber = &OverlayUnexpected<decltype(table.has_exit_subscriber)>::call;
  table.subscribers = &OverlayUnexpected<decltype(table.subscribers)>::call;
  table.document_id = &OverlayUnexpected<decltype(table.document_id)>::call;
  table.emit_open = &OverlayUnexpected<decltype(table.emit_open)>::call;
  table.emit_exit = &OverlayUnexpected<decltype(table.emit_exit)>::call;
  table.emit_session = &OverlayUnexpected<decltype(table.emit_session)>::call;
  table.log = &OverlayUnexpected<decltype(table.log)>::call;
  table.font_text_advance = &OverlayUnexpected<decltype(table.font_text_advance)>::call;
  table.log_enabled = &OverlayUnexpected<decltype(table.log_enabled)>::call;
  table.input_snapshot = &OverlayUnexpected<decltype(table.input_snapshot)>::call;
  table.protection_open = &OverlayUnexpected<decltype(table.protection_open)>::call;
  table.protection_close = &OverlayUnexpected<decltype(table.protection_close)>::call;
  table.protection_encrypted = &OverlayUnexpected<decltype(table.protection_encrypted)>::call;
  table.protection_size = &OverlayUnexpected<decltype(table.protection_size)>::call;
  table.protection_stream = &OverlayUnexpected<decltype(table.protection_stream)>::call;
  table.file_seek = &OverlayUnexpected<decltype(table.file_seek)>::call;
  table.file_size = &OverlayUnexpected<decltype(table.file_size)>::call;
  table.path_remove_tree = &OverlayUnexpected<decltype(table.path_remove_tree)>::call;
  table.cache_lock = &OverlayUnexpected<decltype(table.cache_lock)>::call;
  table.cache_unlock = &OverlayUnexpected<decltype(table.cache_unlock)>::call;
  table.scratch_claim = &OverlayUnexpected<decltype(table.scratch_claim)>::call;
  table.scratch_release = &OverlayUnexpected<decltype(table.scratch_release)>::call;
  table.inflate_oom_log = &OverlayUnexpected<decltype(table.inflate_oom_log)>::call;
  table.build_metrics = &OverlayUnexpected<decltype(table.build_metrics)>::call;
  table.build_allocator = &OverlayUnexpected<decltype(table.build_allocator)>::call;
  table.font_variant = &OverlayUnexpected<decltype(table.font_variant)>::call;
  table.font_line_height = &OverlayUnexpected<decltype(table.font_line_height)>::call;
  table.font_ready = &OverlayUnexpected<decltype(table.font_ready)>::call;
  table.font_codepoint = &OverlayUnexpected<decltype(table.font_codepoint)>::call;
  table.hyphen_language = &OverlayUnexpected<decltype(table.hyphen_language)>::call;
  table.file_position = &OverlayUnexpected<decltype(table.file_position)>::call;
  table.file_flush = &OverlayUnexpected<decltype(table.file_flush)>::call;
  table.framebuffer_lend = &OverlayUnexpected<decltype(table.framebuffer_lend)>::call;
  table.framebuffer_restore = &OverlayUnexpected<decltype(table.framebuffer_restore)>::call;

  return table;
}

inline LegacyEpubLeaves overlayLegacyLeaves() {
  LegacyEpubLeaves table{};
  table.physical = overlayUnexpectedLeaves();
  table.book.book_author = &OverlayUnexpected<decltype(table.book.book_author)>::call;
  table.book.book_cache_path = &OverlayUnexpected<decltype(table.book.book_cache_path)>::call;
  table.book.book_clear_cache = &OverlayUnexpected<decltype(table.book.book_clear_cache)>::call;
  table.book.book_clear_extractor = &OverlayUnexpected<decltype(table.book.book_clear_extractor)>::call;
  table.book.book_close = &OverlayUnexpected<decltype(table.book.book_close)>::call;
  table.book.book_cumulative_size = &OverlayUnexpected<decltype(table.book.book_cumulative_size)>::call;
  table.book.book_install_extractor = &OverlayUnexpected<decltype(table.book.book_install_extractor)>::call;
  table.book.book_language = &OverlayUnexpected<decltype(table.book.book_language)>::call;
  table.book.book_load = &OverlayUnexpected<decltype(table.book.book_load)>::call;
  table.book.book_open = &OverlayUnexpected<decltype(table.book.book_open)>::call;
  table.book.book_path = &OverlayUnexpected<decltype(table.book.book_path)>::call;
  table.book.book_progress = &OverlayUnexpected<decltype(table.book.book_progress)>::call;
  table.book.book_protection_error = &OverlayUnexpected<decltype(table.book.book_protection_error)>::call;
  table.book.book_resolve_href = &OverlayUnexpected<decltype(table.book.book_resolve_href)>::call;
  table.book.book_setup_cache = &OverlayUnexpected<decltype(table.book.book_setup_cache)>::call;
  table.book.book_size = &OverlayUnexpected<decltype(table.book.book_size)>::call;
  table.book.book_spine = &OverlayUnexpected<decltype(table.book.book_spine)>::call;
  table.book.book_spine_count = &OverlayUnexpected<decltype(table.book.book_spine_count)>::call;
  table.book.book_spine_for_size = &OverlayUnexpected<decltype(table.book.book_spine_for_size)>::call;
  table.book.book_text_reference = &OverlayUnexpected<decltype(table.book.book_text_reference)>::call;
  table.book.book_title = &OverlayUnexpected<decltype(table.book.book_title)>::call;
  table.book.book_toc = &OverlayUnexpected<decltype(table.book.book_toc)>::call;
  table.book.book_toc_count = &OverlayUnexpected<decltype(table.book.book_toc_count)>::call;
  table.book.book_toc_for_spine = &OverlayUnexpected<decltype(table.book.book_toc_for_spine)>::call;
  table.book.bookmarks_load = &OverlayUnexpected<decltype(table.book.bookmarks_load)>::call;
  table.book.bookmarks_save = &OverlayUnexpected<decltype(table.book.bookmarks_save)>::call;
  table.book.recents_add = &OverlayUnexpected<decltype(table.book.recents_add)>::call;
  return table;
}
