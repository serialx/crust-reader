cmake_minimum_required(VERSION 3.20)
project(crosspoint_reader_tests C CXX)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)
include(cmake/compiler_cache.cmake)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

# Native fixtures use the same app-test and SD catalog ABI as the host archive.
add_compile_definitions(XP_APP_TEST XP_SD_FONT_CATALOG)
include_directories(${CMAKE_CURRENT_SOURCE_DIR}/font_cache/legacy
  ${CMAKE_CURRENT_SOURCE_DIR}/sdfont_legacy/abi)

option(CROSSPOINT_TEST_ASAN "Instrument C/C++ host tests with AddressSanitizer" OFF)
if(CROSSPOINT_TEST_ASAN)
  add_compile_options(-fsanitize=address -fno-omit-frame-pointer)
  add_link_options(-fsanitize=address)
endif()

if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Release)
endif()

include(FetchContent)

FetchContent_Declare(
  googletest
  GIT_REPOSITORY https://github.com/google/googletest.git
  GIT_TAG v1.17.0
)

set(gtest_force_shared_crt ON CACHE BOOL "" FORCE)
set(INSTALL_GTEST OFF CACHE BOOL "" FORCE)
set(BUILD_GMOCK OFF CACHE BOOL "" FORCE)
FetchContent_MakeAvailable(googletest)

get_filename_component(REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/.." ABSOLUTE)

set(XP_FFI_HOST_FEATURES "chapter-test,chapter-trace,package-trace,display-panel,app-test,section-test,sd-font-catalog" CACHE STRING "Cargo features for host tests")
if(NOT XP_FFI_HOST_FEATURES MATCHES "(^|,)display-panel(,|$)")
  set(XP_FFI_HOST_FEATURES "${XP_FFI_HOST_FEATURES},display-panel" CACHE STRING "Cargo features for host tests" FORCE)
endif()
if((DISPLAY_TRACE_STRIPS OR STRIP_SPIKE OR STRIP_PLAN) AND NOT XP_FFI_HOST_FEATURES MATCHES "(^|,)reader-strips(,|$)")
  set(XP_FFI_HOST_FEATURES "${XP_FFI_HOST_FEATURES},reader-strips" CACHE STRING "Cargo features for host tests" FORCE)
endif()
if(NOT XP_FFI_HOST_FEATURES MATCHES "(^|,)section-test(,|$)")
  set(XP_FFI_HOST_FEATURES "${XP_FFI_HOST_FEATURES},section-test" CACHE STRING "Cargo features for host tests" FORCE)
endif()
if(NOT XP_FFI_HOST_FEATURES MATCHES "(^|,)app-test(,|$)")
  set(XP_FFI_HOST_FEATURES "${XP_FFI_HOST_FEATURES},app-test" CACHE STRING "Cargo features for host tests" FORCE)
endif()
include(${REPO_ROOT}/test/cmake/xp_ffi_host.cmake)
include(${REPO_ROOT}/test/cmake/xp_test_arduinojson.cmake)
find_package(Python3 REQUIRED COMPONENTS Interpreter)

add_library(crosspoint_test_common INTERFACE)
target_link_libraries(crosspoint_test_common INTERFACE xp_ffi_host)
target_include_directories(crosspoint_test_common INTERFACE
  ${REPO_ROOT}
  ${REPO_ROOT}/lib
)
target_compile_options(crosspoint_test_common INTERFACE
  -Wall
  -Wextra
  -pedantic
)

enable_testing()
include(GoogleTest)
include(cmake/test_lanes.cmake)
include(cmake/reader_archives.cmake)
add_custom_target(xp_on_demand_binaries)

add_subdirectory(streaming_json_parser)
add_subdirectory(plugin_catalog_paging)
add_subdirectory(url_utils)
add_subdirectory(release_json_parser)
add_subdirectory(differential_rounding)
add_subdirectory(hyphenation_eval)
add_subdirectory(utf8_compose)
add_subdirectory(html_to_plain_text)
add_subdirectory(library_text)
add_subdirectory(library_format)
add_subdirectory(library_index_file)
add_subdirectory(library_builder)
add_subdirectory(hal_contract)
add_subdirectory(minibidi_arabic)
add_subdirectory(bidi_diff)
add_subdirectory(credential_integrity)
add_subdirectory(xml_parser_utils)
add_subdirectory(token_boundary)
add_subdirectory(koreader_xpath_resolver)
add_subdirectory(progress_comparison)
add_subdirectory(sync_extensions)
add_subdirectory(font_cache_manager)
add_subdirectory(nothrow_allocation)
add_subdirectory(log_lite)
add_subdirectory(css_parser)
add_subdirectory(chapter_html_slim_parser)
add_subdirectory(section_golden)
add_subdirectory(page_codec_diff)
add_subdirectory(page_load)
add_subdirectory(reader_page_owner)
add_subdirectory(replay_ownership/h4)
add_subdirectory(replay_ownership/h5)
add_subdirectory(reader_render_resources)
add_subdirectory(page_image_pin)
add_subdirectory(korean_line_breaking)
add_subdirectory(em_dash_line_breaking)
add_subdirectory(ligature_guard)
add_subdirectory(page_link)
add_subdirectory(content_opf_parser)
add_subdirectory(chapter_position)
add_subdirectory(reader_lifecycle)
add_subdirectory(reader_harden)
add_subdirectory(book_metadata_cache)
add_subdirectory(home_button)
add_subdirectory(button_press_navigation)

add_subdirectory(inflate_stream)
add_subdirectory(inflate_reader)
add_subdirectory(zip_file)
add_subdirectory(fs_helpers)
add_test(NAME static_loans COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/static_loans/check.py)
add_test(NAME static_loans_tests
  COMMAND ${Python3_EXECUTABLE} -m unittest discover -s ${CMAKE_CURRENT_SOURCE_DIR}/static_loans)
add_test(NAME file_row_icons COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/file_icons/check.py)
add_test(NAME files_card_order COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/files1/check.py)
add_test(NAME files_button_timeline COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/files1/timeline.py)
add_test(NAME files_order_ranges COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/files1/ranges.py)
add_subdirectory(http_header)
# The server oracle compiles the production server, which includes the generated
# web page headers. Generate them into the build tree with the firmware pre-build
# script so the oracle never reads a header left in src/network/html by an
# earlier firmware build.
set(XP_TEST_WEB_DIR "${CMAKE_BINARY_DIR}/generated/web")
file(GLOB_RECURSE XP_TEST_WEB_ASSETS CONFIGURE_DEPENDS
  ${REPO_ROOT}/src/*.html ${REPO_ROOT}/src/*.js ${REPO_ROOT}/src/*.css ${REPO_ROOT}/src/*.svg)
add_custom_target(xp_test_web_assets ALL
  COMMAND ${Python3_EXECUTABLE} ${REPO_ROOT}/scripts/build_html.py --output-root ${XP_TEST_WEB_DIR}
  WORKING_DIRECTORY ${REPO_ROOT}
  DEPENDS ${REPO_ROOT}/scripts/build_html.py ${XP_TEST_WEB_ASSETS}
  COMMENT "Generating web asset headers for host oracles"
  VERBATIM)
add_subdirectory(web_server)
add_subdirectory(txt_to_html)

add_subdirectory(absolute_grayscale)

add_subdirectory(gif_support)
add_subdirectory(png_to_bmp)
add_subdirectory(bmp_to_bmp)
add_subdirectory(viewer_page)
add_subdirectory(viewer_cover)

add_subdirectory(sd_card_font)
add_subdirectory(font_installer)
add_subdirectory(sdfont_diff)
add_subdirectory(sd_font_registry)
add_subdirectory(font_manifest_reader)
add_subdirectory(font_registry)
add_subdirectory(clipping_preview)
add_subdirectory(glyph_bitmap)

add_subdirectory(clipping_store)
add_subdirectory(clipping_sync)
add_subdirectory(reader_session)
add_subdirectory(reader_strip_buffers)
add_subdirectory(plugin_manifest_classification)
add_subdirectory(plugin_picker_layout)
add_test(NAME plugin_browse_list_index
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_plugin_browse_list_index.py
    ${CMAKE_CXX_COMPILER} ${XP_TEST_ARDUINOJSON_SRC} ${XP_FFI_HOST_ARCHIVE})
add_subdirectory(protected_paths)

add_test(NAME rust_ports COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_rust_ports.py)
add_test(NAME settings_border COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/settings_border/check.py
  WORKING_DIRECTORY ${REPO_ROOT})
add_test(NAME files_border COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/files_border/check.py
  WORKING_DIRECTORY ${REPO_ROOT})
add_test(NAME family_border_tests COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/files_border/test_check.py
  WORKING_DIRECTORY ${REPO_ROOT})
# Exercise the CI Clippy import from the repository root without PYTHONPATH or site packages.
add_test(NAME idiom_ratchet_import COMMAND ${Python3_EXECUTABLE} -ES -c "from scripts import idiom_ratchet as ratchet"
  WORKING_DIRECTORY ${REPO_ROOT})
add_test(NAME idiom_ratchet COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_idiom_ratchet.py)
add_test(NAME idiom_sweep COMMAND ${Python3_EXECUTABLE} -m unittest discover
  -s ${CMAKE_CURRENT_SOURCE_DIR} -p test_idiom_sweep.py)
add_test(NAME select_tests COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_select_tests.py)
add_test(NAME select_map COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/select_tests.py
  HEAD HEAD --build ${CMAKE_BINARY_DIR} WORKING_DIRECTORY ${REPO_ROOT})
add_test(NAME reader_chain_guard COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_reader_chain_guard.py)
add_test(NAME release_license COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_release_license.py)
add_test(NAME release_assets COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_release_assets.py)
add_test(NAME ci_release_image COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_ci_release_image.py)
add_executable(ForkProbe ForkProbe.cpp)
add_test(NAME host_helpers COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/host_helpers.py
  $<TARGET_FILE:ForkProbe>)
add_test(NAME build_cost_tools COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_build_cost_tools.py)
add_test(NAME builtin_font_tables COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_builtin_font_tables.py)
add_test(NAME font_presets COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_font_presets.py)
find_program(NODE_EXECUTABLE node)
add_test(NAME webui_plugin_navigation COMMAND ${NODE_EXECUTABLE} --test
  ${CMAKE_CURRENT_SOURCE_DIR}/test_webui_plugin_navigation.cjs)
if(NOT NODE_EXECUTABLE)
  set_tests_properties(webui_plugin_navigation PROPERTIES DISABLED TRUE)
  message(STATUS "Disabled webui_plugin_navigation (requires Node.js)")
endif()
add_test(NAME c3_jump_layout COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_c3_jump_layout.py)
add_executable(static_guard test_static_guard.c ${REPO_ROOT}/src/platform/static_guard.c)
target_compile_definitions(static_guard PRIVATE __riscv=1)
add_test(NAME static_guard COMMAND static_guard)
add_test(NAME cost_meter COMMAND ${Python3_EXECUTABLE} -m unittest discover -s ${CMAKE_CURRENT_SOURCE_DIR} -p test_cost.py)
add_test(NAME service_logs COMMAND ${Python3_EXECUTABLE} -m unittest discover -s ${CMAKE_CURRENT_SOURCE_DIR} -p test_service_logs.py)
add_test(NAME simple_band_window COMMAND ${Python3_EXECUTABLE} -m unittest discover
  -s ${CMAKE_CURRENT_SOURCE_DIR}/simple_screen_wire -p test_band_window.py)

# CI runs compare_firmware with pyelftools. It skips firmware_size without RV32 binutils.
add_test(NAME compare_firmware COMMAND ${Python3_EXECUTABLE} -m unittest discover -s test -p test_compare_firmware.py
  WORKING_DIRECTORY ${REPO_ROOT})
add_test(NAME firmware_size COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_firmware_size.py)
execute_process(COMMAND ${Python3_EXECUTABLE} -c "from elftools.elf.elffile import ELFFile"
  RESULT_VARIABLE elf_status ERROR_QUIET)
if(elf_status EQUAL 0)
  execute_process(COMMAND ${Python3_EXECUTABLE} -c [[
from firmware_size import tool_prefix
import shutil, sys
prefix = tool_prefix()
tools = ('as', 'ld', 'objcopy', 'objdump', 'nm', 'readelf')
sys.exit(not all(shutil.which(prefix + tool) for tool in tools))
]] WORKING_DIRECTORY ${REPO_ROOT}/scripts RESULT_VARIABLE binutils_status)
  if(NOT binutils_status EQUAL 0)
    set_tests_properties(firmware_size PROPERTIES DISABLED TRUE)
    message(STATUS "Disabled firmware_size (requires RV32 binutils)")
  endif()
else()
  set_tests_properties(compare_firmware firmware_size PROPERTIES DISABLED TRUE)
  message(STATUS "Disabled compare_firmware and firmware_size (requires pyelftools)")
endif()
add_test(NAME rust_host_link COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_rust_host.py)
add_test(NAME patch_arduino_hwcdc COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_patch_arduino_hwcdc.py)
add_test(NAME board_features COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_board_features.py)
add_test(NAME rust_speed COMMAND ${Python3_EXECUTABLE} ${REPO_ROOT}/scripts/rust_speed.py --check)
add_test(NAME action_score COMMAND ${Python3_EXECUTABLE} -m unittest discover
  -s ${CMAKE_CURRENT_SOURCE_DIR}/action_score -p "test_*.py")
add_test(NAME simple_screen_wire_gate COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/simple_screen_wire/test_verify.py)
add_test(NAME stack_routes COMMAND ${Python3_EXECUTABLE} -m unittest discover
  -s ${CMAKE_CURRENT_SOURCE_DIR}/stack_routes -p "test_*.py")
add_test(NAME rust_display_features COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_rust_display_features.py)
add_test(NAME TrustedTimeTimezone COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_trusted_time.py)
add_test(NAME RemoteButtonInputIntegration COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_remote_button_input.py)
add_test(NAME translation_spacing COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_translation_spacing.py)
add_test(NAME confirmation_translations COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_confirmation_translations.py)
add_test(NAME BleLearning COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_ble_learning.py ${XP_FFI_HOST_ARCHIVE})
add_subdirectory(ble_link_note_title)
add_subdirectory(ble_chapter_build_gate)
add_subdirectory(ble_remote_turn_gate)

add_subdirectory(${REPO_ROOT}/lib/BlePageTurner/test BlePageTurnerTests)

add_test(NAME selection_buttons COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_selection_buttons.py)
add_test(NAME button_remap_release COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_button_remap_release.py)
add_test(NAME touch_off_menu_tap COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_touch_off_menu_tap.py)
add_test(NAME dictionary_side_button_navigation COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_dictionary_side_button_navigation.py
  WORKING_DIRECTORY ${REPO_ROOT}/rust)
set_tests_properties(dictionary_side_button_navigation PROPERTIES
  ENVIRONMENT "CARGO_NET_OFFLINE=true;CARGO_TARGET_DIR=${CMAKE_BINARY_DIR}/rust-test-target")

# The keyboard probe links an rlib. Use the host archive's compiler even when
# rustup would select another toolchain inside the rust/ workspace.
execute_process(COMMAND ${XP_FFI_RUSTC} --print sysroot WORKING_DIRECTORY ${CMAKE_BINARY_DIR}
  OUTPUT_VARIABLE host_sysroot OUTPUT_STRIP_TRAILING_WHITESPACE COMMAND_ERROR_IS_FATAL ANY)
add_test(NAME legacy_keyboard COMMAND ${CMAKE_COMMAND} -E env "PATH=${host_sysroot}/bin:$ENV{PATH}"
  "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}" ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/dlg_legacy/keyboard.py)
add_test(NAME clipping_highlight_planes COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_clipping_highlight_planes.py)
add_test(NAME clipping_selection_text COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_clipping_selection_text.py)

add_test(NAME recursive_dictionary COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_recursive_dictionary.py)

set_tests_properties(selection_buttons clipping_highlight_planes button_remap_release touch_off_menu_tap PROPERTIES
  ENVIRONMENT "XP_TEST_RUST_ARCHIVE=${XP_READER_ARCHIVE_app}")

add_subdirectory(expat_compat)
set_tests_properties(clipping_selection_text recursive_dictionary PROPERTIES
  ENVIRONMENT "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}")
add_subdirectory(text_golden)
# Rebuilds two targets with temporary omissions in their generated sources.
add_test(NAME owner_mutations COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/text_golden/owner_mutations.py ${CMAKE_BINARY_DIR})
set_tests_properties(owner_mutations PROPERTIES LABELS mutation RUN_SERIAL TRUE)
add_subdirectory(textm_diff)
add_subdirectory(font_diff)

add_subdirectory(page_golden)
add_subdirectory(line_render_golden)
add_subdirectory(glyph_diff)
add_subdirectory(xtc_diff)
add_subdirectory(xtc_parser)

add_subdirectory(inflate_small)
add_subdirectory(sdfont_pool_diff)
add_subdirectory(sdfont_owner)

add_subdirectory(h6_diagnostics)
add_subdirectory(page_diagnostics)
add_subdirectory(chapter_diagnostics)
add_test(NAME net_diagnostics COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/net_diagnostics/run.py)

add_subdirectory(display_trace)
add_test(NAME i18n_oracle COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/i18n_oracle/run.py
  --archives ${XP_READER_ARCHIVE_i18n_all} ${XP_READER_ARCHIVE_i18n_en_fr} ${XP_READER_ARCHIVE_i18n_stripped})
add_subdirectory(settings_store)
add_test(NAME settings_table COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/settings_table/run.py
  --build ${CMAKE_CURRENT_BINARY_DIR}/settings_table --archive ${XP_FFI_HOST_ARCHIVE})
add_subdirectory(bookmark_bytes)
add_subdirectory(clipping_bytes)
add_subdirectory(library_oracle)

add_subdirectory(ui_runtime)
add_subdirectory(reader_chrome)
add_subdirectory(reader_children)


add_subdirectory(sync_golden)

add_subdirectory(font_cache)
add_subdirectory(font_pack)

add_subdirectory(font_manager)

add_subdirectory(vector_font)
add_subdirectory(web_jobs)
add_subdirectory(ota_policy)
add_subdirectory(ui_utility)
add_subdirectory(keyboard_oracle)

add_subdirectory(plugin_policy)
add_subdirectory(plugin_event_budget)
# Native and Rust plugin credentials on the shipping request path. It builds
# its own xp-ffi archive with the host-only plugin-credential-oracle feature.
add_test(NAME plugin_catalog_credentials
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/plugin_catalog/credentials/run.py
    --build ${CMAKE_CURRENT_BINARY_DIR}/plugin_catalog_credentials --json-include ${XP_TEST_ARDUINOJSON_SRC})
# Share release intermediates only. Cargo publishes the oracle's different
# feature set to its own target directory, never over the shipping archive.
set_tests_properties(plugin_catalog_credentials PROPERTIES TIMEOUT 1800
  ENVIRONMENT "CARGO_BUILD_BUILD_DIR=${reader_root}/shipping")

add_subdirectory(hal_policy)
set_tests_properties(TrustedTimeTimezone RemoteButtonInputIntegration PROPERTIES
  ENVIRONMENT "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}")

add_subdirectory(book_io)
add_test(NAME BookAllocationOracle COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/book_io/allocation_oracle.py ${XP_READER_ARCHIVE_app})
add_subdirectory(ui_settings)
add_subdirectory(text_settings)
add_subdirectory(ui_network)
add_subdirectory(section_io)
add_test(NAME i18n_rust_ids COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/i18n_oracle/test_ids.py)
add_test(NAME i18n_index COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/i18n_oracle/test_index.py)
add_subdirectory(dictionary_ui)
add_subdirectory(home_ui)

add_subdirectory(boot_ui)
add_subdirectory(end_oracle)

add_subdirectory(dictionary_engine)
add_subdirectory(ui_catalog)

add_subdirectory(koreader_ui)

add_subdirectory(ui_updates)

add_subdirectory(ui_header)

add_subdirectory(xtc_owner)

add_subdirectory(reader_persistence)
add_subdirectory(reader_relays)


add_subdirectory(reader_protection)
add_subdirectory(runtime_hal)

add_subdirectory(runtime_input)
add_subdirectory(serial_control)
add_subdirectory(runtime_ble)

add_subdirectory(image_probe)
add_subdirectory(jpeg_header_guard)
add_subdirectory(sdfat_names)
add_subdirectory(reader_document_id)

add_test(NAME PanelReferenceReaders
  COMMAND ${Python3_EXECUTABLE} -m unittest discover -s ${CMAKE_CURRENT_SOURCE_DIR}/panel_reference -p "test_*.py")

option(CRUST_TEST_ALLOW_NO_PILLOW "Allow reduced UI checks when the configure Python lacks Pillow" OFF)
execute_process(COMMAND ${Python3_EXECUTABLE} -c "from PIL import Image"
  RESULT_VARIABLE pillow_status ERROR_QUIET)
if(pillow_status EQUAL 0)
  add_test(NAME crosspoint COMMAND ${Python3_EXECUTABLE} -m unittest discover
    -s ${CMAKE_CURRENT_SOURCE_DIR}/reference -p test_crosspoint.py)
  add_test(NAME ui_screens COMMAND ${Python3_EXECUTABLE} -m unittest discover -s test/ui_screens
    WORKING_DIRECTORY ${REPO_ROOT})
elseif(CRUST_TEST_ALLOW_NO_PILLOW)
  message(STATUS "Skipping full ui_screens discovery (requires Pillow). Running theme checks only.")
  add_test(NAME ui_theme_repeats COMMAND ${Python3_EXECUTABLE} -m unittest discover
    -s ${CMAKE_CURRENT_SOURCE_DIR}/ui_screens -p test_theme_repeats.py)
else()
  set(pillow_error "ui_screens needs Pillow. Configure with -DPython3_EXECUTABLE=/path/to/python-with-Pillow")
  message(STATUS "${pillow_error}")
  add_test(NAME ui_screens COMMAND ${Python3_EXECUTABLE} -c "import sys; sys.exit(sys.argv[1])" "${pillow_error}")
endif()

# The C++ shaper of CrossPoint, frozen as the reference of the Rust one.
set(SHAPER_REFERENCE ${CMAKE_CURRENT_SOURCE_DIR}/shaper_reference)
file(GLOB OT_SHAPER_SOURCES ${SHAPER_REFERENCE}/OtShaper/*.cpp)
set(OT_SHAPER_INCLUDE_DIR ${SHAPER_REFERENCE}/OtShaper)
add_subdirectory(ot_shaper)
add_subdirectory(shape_diff)
add_subdirectory(complex_shaper)
add_subdirectory(flash_blob_cache)
add_subdirectory(font_shaping)
add_subdirectory(bmp_stream_writer)
add_test(NAME ImageOps COMMAND ${CMAKE_COMMAND} -E env "CXX=${CMAKE_CXX_COMPILER}"
  "CXX_COMPILER_ARG1=${CMAKE_CXX_COMPILER_ARG1}"
  ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/image_ops/run_image_ops.py)

add_test(NAME replay_ownership_wire COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/h3/check.py)
add_test(NAME replay_ownership_options COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/h7/check.py)
add_test(NAME replay_ownership_list COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/h8/check.py)
add_test(NAME replay_ownership_bands COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/h6/check.py)
add_test(NAME replay_ownership_sleep COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/h9/check.py)
add_test(NAME replay_ownership_chrome COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/h10/compare.py)
add_test(NAME replay_ownership_publish COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p01/check.py)
add_test(NAME replay_ownership_details COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p13/check.py)
add_test(NAME replay_ownership_update COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p12/check.py)
add_test(NAME replay_ownership_reader_list COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p15/check.py)
add_test(NAME replay_ownership_xtc_chapters COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p17/check.py)
add_test(NAME replay_ownership_home COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p14/check.py --faults)
add_test(NAME replay_ownership_option_rows COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p21/check.py)
add_test(NAME replay_ownership_epub COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p18/check.py --faults)
add_test(NAME replay_ownership_clients COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p30/check.py --faults)
add_test(NAME replay_ownership_picture COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/picture/check.py)
add_test(NAME replay_ownership_kept COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/kept/check.py --faults)
add_test(NAME replay_ownership_popup_sources COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/popup/check.py --faults)
add_test(NAME replay_ownership_screens COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/screens/check.py --faults)
add_test(NAME replay_ownership_kept_lists COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p32/check.py --faults)
add_test(NAME replay_ownership_list_retry COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/list_retry/check.py)
add_test(NAME replay_ownership_shown COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p34/check.py --faults)
add_test(NAME replay_ownership_settings_lists COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p35/check.py --faults)
add_test(NAME replay_ownership_withdraw COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p36/check.py --faults)
add_test(NAME replay_ownership_toolbar COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p26/check.py)
add_test(NAME replay_ownership_toolbar_update COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p29/check.py)
add_test(NAME replay_ownership_dialog COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p25/check.py --faults)
add_test(NAME replay_ownership_viewer_rows COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p23/check.py)
add_test(NAME replay_ownership_dictionary COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p22/check.py)
add_test(NAME replay_ownership_viewer_passes COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p24/check.py)
add_test(NAME replay_ownership_layers COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p33/check.py --faults)
add_test(NAME replay_ownership_xtc COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay_ownership/p20/check.py)

if(APPLE)
  add_test(NAME shipping_card_compare COMMAND ${Python3_EXECUTABLE}
    ${CMAKE_CURRENT_SOURCE_DIR}/../rust/crates/crust-sim/card_test.py)
  add_library(shipping_card STATIC ../rust/crates/crust-sim/native/card.cpp)
  target_link_libraries(shipping_card PRIVATE shipping_sdfat)
  target_include_directories(shipping_card PRIVATE ../rust/crates/xp-ffi/include)
  target_compile_definitions(shipping_card PRIVATE XP_SD_FONT_CATALOG)
  add_library(files_card_faults STATIC files1/disk.cpp)
  target_link_libraries(files_card_faults PRIVATE shipping_sdfat)
  target_include_directories(files_card_faults PRIVATE ../rust/crates/xp-ffi/include)
  target_compile_definitions(files_card_faults PRIVATE XP_SD_FONT_CATALOG)
  add_test(NAME files_display_slot COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/files1/slot.py)
  add_test(NAME reader_display_slot COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/files1/reader_slot.py)
  add_test(NAME reader_screenshot COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/files1/reader_shot.py)
  add_test(NAME reader_inputs COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/files1/reader_inputs_test.py)
  add_executable(reader_flash files1/reader_flash.cpp ../rust/crates/crust-sim/native/shape_flash.cpp
                 ../lib/EpdFont/FlashBlobCache.cpp)
  target_include_directories(reader_flash PRIVATE flash_blob_cache/stubs ../lib/EpdFont ../rust/crates/xp-ffi/include)
  target_compile_features(reader_flash PRIVATE cxx_std_20)
  target_compile_definitions(reader_flash PRIVATE FLASH_BLOB_CACHE_EXTERNAL_BACKEND)
  target_compile_options(reader_flash PRIVATE -UNDEBUG)
  add_test(NAME reader_flash COMMAND reader_flash)
  add_test(NAME reader_sets COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/files1/reader_sets_test.py)
  add_test(NAME reader_child_slots COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/files1/child_slots.py)
  add_test(NAME files_card_bodies COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/files1/bodies.py
    $<TARGET_FILE:files_card_faults> $<TARGET_FILE:shipping_sdfat>)
  add_test(NAME shipping_x3_boot COMMAND ${Python3_EXECUTABLE}
    ${CMAKE_CURRENT_SOURCE_DIR}/../rust/crates/crust-sim/run.py ${CMAKE_CURRENT_BINARY_DIR}/shipping-x3
    $<TARGET_FILE:shipping_card> $<TARGET_FILE:shipping_sdfat>)
  add_test(NAME shipping_x3_output COMMAND ${Python3_EXECUTABLE}
    ${CMAKE_CURRENT_SOURCE_DIR}/probe_output/output_test.py ${CMAKE_CURRENT_BINARY_DIR}/shipping-x3/probe)
  set_tests_properties(shipping_x3_boot PROPERTIES FIXTURES_SETUP shipping_probe)
  set_tests_properties(shipping_x3_output PROPERTIES FIXTURES_REQUIRED shipping_probe)
endif()

xp_test_lanes()
get_property(suite_dirs DIRECTORY PROPERTY SUBDIRECTORIES)
foreach(dir IN LISTS suite_dirs)
  get_property(mixed DIRECTORY "${dir}" PROPERTY XP_MIXED_LANES)
  if(NOT mixed)
    set_property(DIRECTORY "${dir}" APPEND PROPERTY LABELS default)
  endif()
endforeach()
