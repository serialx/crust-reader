#include "epub_fixture_abi.h"
static auto legacyRender = unexpectedLegacyPageServices();
static int modelDepth = 0;
static EpubReaderActivity* activeEpub = nullptr;
static ReaderActivity* activeBase = nullptr;

static void leaf() { assert(modelDepth == 0); }

template <typename Signature> struct Unexpected;
template <typename Result, typename... Args> struct Unexpected<Result (*)(Args...)> {
  static Result call(Args...) {
    leaf();
    assert(false && "unexpected helper-session leaf");
    std::abort();
  }
};
#define UNUSED_LEAF(field) table.field = &Unexpected<decltype(table.field)>::call

static const XpAppResources resources = [] {
  XpAppResources table{};
  static_assert(sizeof(XpAppResources) == 46 * sizeof(void (*)()) + sizeof(void*));
  UNUSED_LEAF(settings_snapshot);
  UNUSED_LEAF(recents_visit);
  UNUSED_LEAF(recent_missing);
  UNUSED_LEAF(recent_update);
  UNUSED_LEAF(opds_count);
  UNUSED_LEAF(xtc_storage);
  UNUSED_LEAF(library_open);
  UNUSED_LEAF(library_count);
  UNUSED_LEAF(library_row);
  UNUSED_LEAF(library_close);
  UNUSED_LEAF(library_rebuild);
  UNUSED_LEAF(book_open);
  UNUSED_LEAF(book_cache);
  UNUSED_LEAF(book_load);
  UNUSED_LEAF(book_generate_thumb);
  UNUSED_LEAF(book_generate_thumb_from_source);
  UNUSED_LEAF(book_close);
  UNUSED_LEAF(path_exists);
  UNUSED_LEAF(thumbnail_path);
  UNUSED_LEAF(bitmap_open);
  UNUSED_LEAF(bitmap_info);
  UNUSED_LEAF(bitmap_draw);
  UNUSED_LEAF(bitmap_close);
  UNUSED_LEAF(theme_snapshot);
  UNUSED_LEAF(translate);
  UNUSED_LEAF(header_draw);
  UNUSED_LEAF(footer_draw);
  UNUSED_LEAF(placeholder_draw);
  UNUSED_LEAF(popup_draw);
  UNUSED_LEAF(popup_progress);
  UNUSED_LEAF(icon_draw);
  UNUSED_LEAF(text_draw);
  UNUSED_LEAF(text_width);
  UNUSED_LEAF(line_height);
  UNUSED_LEAF(text_wrap);
  UNUSED_LEAF(text_truncate);
  UNUSED_LEAF(text_box_height);
  UNUSED_LEAF(region_size);
  UNUSED_LEAF(region_read);
  UNUSED_LEAF(region_write);
  UNUSED_LEAF(rounded_mask);
  UNUSED_LEAF(polygon_draw);
  UNUSED_LEAF(paint_scene);
  UNUSED_LEAF(refresh);
  UNUSED_LEAF(buffer_allocate);
  UNUSED_LEAF(buffer_release);
  return table;
}();

static const XpAppRuntime runtime = [] {
  XpAppRuntime table{};
  static_assert(sizeof(XpAppRuntime) == 34 * sizeof(void (*)()));
  table.render_owned_by_current_task_retire_p18 = []() -> uint8_t { return 0; };
  UNUSED_LEAF(input_mapped_snapshot);
  UNUSED_LEAF(input_shared_power_mode);
  UNUSED_LEAF(input_power_confirm);
  UNUSED_LEAF(input_remote_click);
  UNUSED_LEAF(loop_settings);
  UNUSED_LEAF(display_geometry);
  UNUSED_LEAF(header_back_clear);
  UNUSED_LEAF(now_ms);
  UNUSED_LEAF(delay_ms);
  UNUSED_LEAF(idle_wait);
  UNUSED_LEAF(yield_task);
  UNUSED_LEAF(power_saving);
  UNUSED_LEAF(tilt_update);
  UNUSED_LEAF(battery_capacity_step);
  UNUSED_LEAF(fading_fix);
  UNUSED_LEAF(memory_diagnostic);
  UNUSED_LEAF(console_service);
  UNUSED_LEAF(screenshot);
  UNUSED_LEAF(touch_feedback);
  UNUSED_LEAF(frontlight_present);
  UNUSED_LEAF(frontlight_state);
  UNUSED_LEAF(frontlight_set);
  UNUSED_LEAF(settings_save);
  UNUSED_LEAF(ble_tick);
  UNUSED_LEAF(ble_before_screen_change);
  UNUSED_LEAF(sleep_enter);
  UNUSED_LEAF(diagnostic);
  UNUSED_LEAF(render_lock);
  UNUSED_LEAF(render_try_lock);
  UNUSED_LEAF(render_unlock);
  UNUSED_LEAF(model_lock);
  UNUSED_LEAF(model_unlock);
  UNUSED_LEAF(notify_render);
  table.render_lock = []() -> void* {
    leaf();
    assert(activeEpub && !lockDepth);
    return new RenderLock;
  };
  table.render_unlock = [](void* token) {
    leaf();
    assert(activeEpub && token && lockDepth == 1);
    delete static_cast<RenderLock*>(token);
  };
  table.model_lock = [] {
    assert(!modelDepth);
    ++modelDepth;
  };
  table.model_unlock = [] {
    assert(modelDepth == 1);
    --modelDepth;
  };
  return table;
}();

static XpUiReaderRenderServices renderServices{
    nullptr,
    &Unexpected<uint32_t (*)(void*, uint8_t)>::call,
    [](void* context, const XpUiReaderRenderOp* operation) -> uint32_t {
      leaf();
      assert(activeEpub && context == activeEpub && lockDepth == 1 && operation);
      assert(!operation->buffer && !operation->reserved && !operation->y && !operation->rows &&
             !operation->offset && !operation->value);
      switch (static_cast<XpUiReaderRenderOperation>(operation->kind)) {
        case XP_UI_READER_RENDER_CLEANUP:
          assert(operation->mode == 0);
          activeEpub->renderer.cleanupGrayscaleWithFrameBuffer();
          break;
        case XP_UI_READER_RENDER_DISPLAY_ASYNC:
          assert(operation->mode == XP_UI_FAST);
          activeEpub->renderer.displayBufferAsync(HalDisplay::FAST_REFRESH);
          break;
        case XP_UI_READER_RENDER_DISPLAY:
          assert(operation->mode == XP_UI_FAST);
          activeEpub->renderer.displayBuffer(HalDisplay::FAST_REFRESH);
          break;
        default:
          assert(false && "unexpected helper render operation");
          std::abort();
      }
      return 0;
    }};

static const XpEpubLeaves leaves = [] {
  XpEpubLeaves table{};
  static_assert(sizeof(XpEpubLeaves) == xpTestEpubLeafCount * sizeof(void (*)()));
  UNUSED_LEAF(render_margins);
  UNUSED_LEAF(render_geometry);
  UNUSED_LEAF(render_restore_bw);
  UNUSED_LEAF(render_discard_bw);
  UNUSED_LEAF(render_orientation);
  UNUSED_LEAF(loan_count);
  UNUSED_LEAF(storage_read_release);

  UNUSED_LEAF(paint_dither);
  UNUSED_LEAF(paint_pixel);
  UNUSED_LEAF(paint_status);
  UNUSED_LEAF(fonts_ensure_loaded);
  UNUSED_LEAF(fonts_release_caches);
  UNUSED_LEAF(fonts_prewarm_begin);
  UNUSED_LEAF(fonts_prewarm_finish_scan);
  UNUSED_LEAF(fonts_prewarm_drop);
  UNUSED_LEAF(fonts_take_corrupt_notice);
#ifndef XP_SD_FONT_CATALOG
  UNUSED_LEAF(font_sizes);
#endif
  UNUSED_LEAF(settings_snapshot);
  UNUSED_LEAF(settings_render_spec);
  UNUSED_LEAF(settings_orientation);
  UNUSED_LEAF(settings_font_size);
  UNUSED_LEAF(settings_line_spacing);
  UNUSED_LEAF(settings_alignment);
  UNUSED_LEAF(settings_focus_reading);
  UNUSED_LEAF(settings_inversion);
  UNUSED_LEAF(settings_ble_enabled);
  UNUSED_LEAF(settings_save);
  UNUSED_LEAF(input_services);
  UNUSED_LEAF(input_facts);
  UNUSED_LEAF(input_pressed);
  UNUSED_LEAF(input_screen_point);
  UNUSED_LEAF(input_screen_tap);
  UNUSED_LEAF(input_raw_contact);
  UNUSED_LEAF(render_busy);
  UNUSED_LEAF(file_open_read);
  UNUSED_LEAF(file_open_write);
  UNUSED_LEAF(file_read);
  UNUSED_LEAF(file_write);
  UNUSED_LEAF(file_close);
  UNUSED_LEAF(path_remove);
  UNUSED_LEAF(path_rename);
  UNUSED_LEAF(path_mkdir);
  UNUSED_LEAF(native_path_hash);
  UNUSED_LEAF(heap_snapshot);
  UNUSED_LEAF(radio_status);
  UNUSED_LEAF(radio_before_build);
  UNUSED_LEAF(radio_settle_start);
  UNUSED_LEAF(radio_holds_heap);
  UNUSED_LEAF(radio_after_paint);
  UNUSED_LEAF(radio_switch_off);
  UNUSED_LEAF(radio_request_connect);
  UNUSED_LEAF(trusted_now);
  UNUSED_LEAF(trusted_sync);
  UNUSED_LEAF(wifi_connected);
  UNUSED_LEAF(wifi_disconnect);
  UNUSED_LEAF(restart_reader);
  UNUSED_LEAF(child_text_settings);
  UNUSED_LEAF(child_selection);

  UNUSED_LEAF(child_wifi);
  UNUSED_LEAF(child_sync);
  UNUSED_LEAF(popup_open);
  UNUSED_LEAF(popup_close);
  UNUSED_LEAF(popup_active);
  UNUSED_LEAF(popup_show);
  UNUSED_LEAF(popup_dismiss);
  UNUSED_LEAF(popup_input);
  UNUSED_LEAF(popup_paint);
  UNUSED_LEAF(popup_process_render);
  UNUSED_LEAF(end_open);
  UNUSED_LEAF(end_close);
  UNUSED_LEAF(end_load);
  UNUSED_LEAF(end_menu_active);
  UNUSED_LEAF(end_input);
  UNUSED_LEAF(end_paint);


  UNUSED_LEAF(recents_remove);
  UNUSED_LEAF(recents_add);
  UNUSED_LEAF(recents_update_path);
  UNUSED_LEAF(state_open_path);
  UNUSED_LEAF(state_set_open_path);
  UNUSED_LEAF(state_reset_reader_count);
  UNUSED_LEAF(state_save);
  UNUSED_LEAF(has_sync_credentials);
  UNUSED_LEAF(has_exit_subscriber);
  UNUSED_LEAF(subscribers);
  UNUSED_LEAF(document_id);
  UNUSED_LEAF(emit_open);
  UNUSED_LEAF(emit_exit);
  UNUSED_LEAF(emit_session);
  UNUSED_LEAF(log);

  UNUSED_LEAF(font_text_advance);
  UNUSED_LEAF(log_enabled);
  UNUSED_LEAF(input_snapshot);

  UNUSED_LEAF(protection_open);
  UNUSED_LEAF(protection_close);
  UNUSED_LEAF(protection_encrypted);
  UNUSED_LEAF(protection_size);
  UNUSED_LEAF(protection_stream);
  UNUSED_LEAF(file_seek);
  UNUSED_LEAF(file_size);
  UNUSED_LEAF(path_remove_tree);
  UNUSED_LEAF(cache_lock);
  UNUSED_LEAF(cache_unlock);
  UNUSED_LEAF(scratch_claim);
  UNUSED_LEAF(scratch_release);
  UNUSED_LEAF(inflate_oom_log);
  UNUSED_LEAF(build_metrics);
  UNUSED_LEAF(build_allocator);
  UNUSED_LEAF(font_variant);
  UNUSED_LEAF(font_line_height);
  UNUSED_LEAF(font_ready);
  UNUSED_LEAF(font_codepoint);
  UNUSED_LEAF(hyphen_language);
  UNUSED_LEAF(file_position);
  UNUSED_LEAF(file_flush);

  UNUSED_LEAF(framebuffer_lend);
  UNUSED_LEAF(framebuffer_restore);
  UNUSED_LEAF(font_ascent);
  table.render_physical_query = [](uint8_t query) -> uint32_t {
    leaf(); assert(activeEpub && lockDepth == 1 && query == XP_EPUB_RENDER_ASYNC_REFRESH);
    return activeEpub->renderer.supportsAsyncRefresh();
  };
  UNUSED_LEAF(render_physical_operation);
  UNUSED_LEAF(image_read_window);
  UNUSED_LEAF(display_source);
  UNUSED_LEAF(framebuffer_view);
  UNUSED_LEAF(child_list_theme);
  UNUSED_LEAF(child_utility_layout);
  UNUSED_LEAF(child_header);
  UNUSED_LEAF(child_utility_footer);
  UNUSED_LEAF(child_qr_draw);
  UNUSED_LEAF(child_toolbar_icon);
  UNUSED_LEAF(child_clear_fonts);
  UNUSED_LEAF(child_prewarm_rows);
  UNUSED_LEAF(child_lookup_init);
  UNUSED_LEAF(child_lookup_drop);
  UNUSED_LEAF(child_lookup_open);
  UNUSED_LEAF(child_lookup_index);
  UNUSED_LEAF(child_lookup_find);
  UNUSED_LEAF(child_lookup_discard);
  UNUSED_LEAF(child_directional_hints);
  UNUSED_LEAF(child_dictionary_popup_layout);
  UNUSED_LEAF(child_wait_paint);
  legacyRender.render_services = [](void* root) -> const XpUiReaderRenderServices* {
    leaf();
    assert(activeEpub && root == activeEpub && lockDepth == 1);
    renderServices.context = root;
    return &renderServices;
  };
  table.render_geometry = [](XpEpubGeometry* out) {
    leaf();
    assert(activeEpub && out && lockDepth == 1);
    *out = {};
  };
  table.render_discard_bw = [] {
    leaf();
    assert(activeEpub && lockDepth == 1);
    activeEpub->renderer.discardStoredBwBuffer();
  };
  table.popup_paint = [](void* popup) {
    leaf();
    assert(activeEpub && popup == &activeEpub->overlayPopup && lockDepth == 1);
    activeEpub->overlayPopup.render(activeEpub->renderer);
  };
  table.settings_snapshot = [](uint8_t resolveFont, XpEpubSettings* out) {
    leaf();
    assert(resolveFont == 0);
    assert(activeBase && !activeEpub && out && !lockDepth);
    *out = {};
    out->orientation = SETTINGS.orientation;
  };
  table.render_orientation = [](uint8_t orientation) {
    leaf();
    assert(activeBase && !activeEpub && !lockDepth);
    ReaderUtils::applyOrientation(activeBase->renderer, orientation);
  };
  return table;
}();
#undef UNUSED_LEAF

void EpubReaderActivity::initialize() {
  assert(!modelDepth);
  if (owner) {
    assert(activeEpub == this && !activeBase);
    return;
  }
  assert(!activeEpub && !activeBase);
  activeEpub = this;
  const XpEpubTestHelpersSeed seed{this, &overlayPopup, 0, static_cast<uint8_t>(overlayPageStored),
                                  static_cast<uint8_t>(overlayRefreshPending)};
  owner = xp_epub_test_helpers_create_legacy_render(&seed, &leaves, &runtime, &resources, &legacyRender);
  assert(owner && !modelDepth);
}
EpubReaderActivity::~EpubReaderActivity() {
  assert(!lockDepth && !modelDepth);
  if (owner) {
    assert(activeEpub == this && !activeBase);
    xp_epub_test_helpers_destroy(owner);
    activeEpub = nullptr;
  }
  assert(!modelDepth);
}
void EpubReaderActivity::observe() {
  assert(owner && activeEpub == this && !modelDepth);
  XpEpubTestHelpersObservation state{};
  xp_epub_test_helpers_observe(owner, &state);
  overlayPageStored = state.stored != 0;
  overlayRefreshPending = state.pending != 0;
  assert(!modelDepth);
}
void EpubReaderActivity::discardOverlayPage() {
  assert(lockDepth == 1);
  initialize();
  xp_epub_test_helpers_discard(owner);
  observe();
}
void EpubReaderActivity::pushOverlayRefresh() {
  assert(lockDepth == 1);
  initialize();
  xp_epub_test_helpers_push(owner);
  observe();
}
void EpubReaderActivity::settleOverlayRefresh() {
  assert(lockDepth == 1);
  initialize();
  xp_epub_test_helpers_settle(owner);
  observe();
}
void EpubReaderActivity::paintOverlayPopup() {
  assert(!lockDepth);
  initialize();
  xp_epub_test_helpers_paint(owner);
  observe();
  assert(!lockDepth);
}

void ReaderActivity::initialize() {
  assert(!modelDepth && !lockDepth);
  if (owner) {
    assert(activeBase == this && !activeEpub);
    return;
  }
  assert(!activeBase && !activeEpub);
  activeBase = this;
  const XpEpubTestHelpersSeed seed{this, nullptr, counter, 0, 0};
  owner = xp_epub_test_helpers_create_legacy_render(&seed, &leaves, &runtime, &resources, &legacyRender);
  assert(owner && !modelDepth);
}
ReaderActivity::~ReaderActivity() {
  assert(!lockDepth && !modelDepth);
  if (owner) {
    assert(activeBase == this && !activeEpub);
    xp_epub_test_helpers_destroy(owner);
    activeBase = nullptr;
  }
  assert(!modelDepth);
}
void ReaderActivity::observe() {
  assert(owner && activeBase == this && !modelDepth && !lockDepth);
  XpEpubTestHelpersObservation state{};
  xp_epub_test_helpers_observe(owner, &state);
  counter = state.refresh;
  assert(!modelDepth);
}
void ReaderActivity::disableFastInitialRefresh() {
  initialize();
  xp_epub_test_helpers_disable_fast(owner);
  observe();
  // One write and no physical calls: report the actual final production value.
  std::printf("counter-write %d\n", counter);
}
void ReaderActivity::applyInitialOrientation() {
  initialize();
  xp_epub_test_helpers_orientation(owner);
  observe();
}
