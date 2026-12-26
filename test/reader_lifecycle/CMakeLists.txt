# A full invocation keeps the original mutant checks and their positive reference.
function(add_reader_test name)
  add_test(NAME ${name} ${ARGN})
  set_tests_properties(${name} PROPERTIES ENVIRONMENT "XP_READER_TEST_PART=positive")
  add_test(NAME ${name}_mutations ${ARGN})
  set_tests_properties(${name}_mutations PROPERTIES LABELS mutation ENVIRONMENT "XP_READER_TEST_PART=all")
endfunction()

find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_reader_test(reader_lifecycle_oracle
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_lifecycle_session.py
)

foreach(mode off on)
  add_reader_test(reader_render_oracle_${mode}
    COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
      ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_render_session.py
      --mode ${mode})
endforeach()

add_executable(ReaderLifecycleAbi abi.cpp)
target_link_libraries(ReaderLifecycleAbi PRIVATE crosspoint_test_common)
target_compile_options(ReaderLifecycleAbi PRIVATE -UNDEBUG)
# The boundary test lists the Rust archive's symbols. Apple's nm rejects objects
# written by a newer LLVM than its own (rustc 1.99 emits LLVM 23), so resolve an
# llvm-nm here instead of relying on NM being exported by hand.
find_program(XP_TEST_NM NAMES llvm-nm
  HINTS /opt/homebrew/opt/llvm/bin /usr/local/opt/llvm/bin)
if(NOT XP_TEST_NM)
  find_program(XP_TEST_NM NAMES nm REQUIRED)
  message(STATUS "reader_lifecycle_abi reads archive symbols with ${XP_TEST_NM}; install llvm-nm if it rejects the archive")
endif()
add_test(NAME reader_lifecycle_abi
  COMMAND ${CMAKE_COMMAND} -E env "NM=${XP_TEST_NM}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_lifecycle_boundary.py
    --repo ${REPO_ROOT} --archive ${XP_FFI_HOST_ARCHIVE}
    --original-executable $<TARGET_FILE:ReaderLifecycleAbi>)

add_test(NAME reader_result_tag_contract
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_result_tags.py
    --repo ${REPO_ROOT} --compiler ${CMAKE_CXX_COMPILER})

foreach(mode blocked failed)
  add_reader_test(reader_render_entry_${mode}
    COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
      ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_render_entry_gate.py --mode ${mode})
endforeach()

add_reader_test(reader_overlay_backup_concurrency
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_overlay_backup_concurrency.py)

add_reader_test(reader_popup_concurrency
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_popup_concurrency.py)

add_reader_test(reader_overlay_install_rejection
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_overlay_install_rejection.py)

add_reader_test(reader_rejected_input_session
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_rejected_input_session.py)

add_reader_test(reader_more_actions_session
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_more_actions_session.py)

set(INPUT_METHODS ${CMAKE_CURRENT_BINARY_DIR}/input_methods.inc)
add_custom_command(OUTPUT ${INPUT_METHODS}
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/extract_input.py ${REPO_ROOT} ${INPUT_METHODS}
  DEPENDS extract_input.py extract.py xtc_menu.inc legacy_utils.inc ${REPO_ROOT}/src/activities/reader/ReaderUtils.h
  VERBATIM)
add_executable(ReaderInputOracle input_oracle.cpp ${INPUT_METHODS})
target_include_directories(ReaderInputOracle PRIVATE ${CMAKE_CURRENT_BINARY_DIR} ${REPO_ROOT}/src/activities/reader)
target_link_libraries(ReaderInputOracle PRIVATE crosspoint_test_common)
add_reader_test(reader_input_oracle
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_shared_input_nav.py
    $<TARGET_FILE:ReaderInputOracle> $<TARGET_FILE:ReaderNavOracle> --mode input
    --repo ${REPO_ROOT})


add_executable(ReaderNavOracle nav_oracle.cpp)
target_compile_definitions(ReaderNavOracle PRIVATE READER_NAV_RUST=1)
target_link_libraries(ReaderNavOracle PRIVATE crosspoint_test_common)
target_include_directories(ReaderNavOracle PRIVATE ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/include)
add_reader_test(reader_nav_oracle
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_shared_input_nav.py
    $<TARGET_FILE:ReaderInputOracle> $<TARGET_FILE:ReaderNavOracle> --mode nav
    --repo ${REPO_ROOT})

add_reader_test(reader_loop_oracle
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_loop_session.py)
add_reader_test(reader_loop_oracle_release
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_loop_session.py --release)

set(BASE_METHODS ${CMAKE_CURRENT_BINARY_DIR}/base_methods.inc)
add_custom_command(OUTPUT ${BASE_METHODS} ${CMAKE_CURRENT_BINARY_DIR}/base_action.inc
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/extract_base.py ${REPO_ROOT} ${BASE_METHODS}
  DEPENDS extract_base.py extract.py ${REPO_ROOT}/test/reader_children/native_oracle/src/activities/reader/ReaderActivity.cpp.txt
    ${REPO_ROOT}/src/activities/reader/EndOfBookOptions.h
  VERBATIM)
add_executable(ReaderBaseOracle base_oracle.cpp ${BASE_METHODS})
target_link_libraries(ReaderBaseOracle PRIVATE crosspoint_test_common)
target_include_directories(ReaderBaseOracle PRIVATE ${CMAKE_CURRENT_BINARY_DIR})
add_reader_test(reader_base_oracle
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_base_owner.py
    $<TARGET_FILE:ReaderBaseOracle> ${CMAKE_CURRENT_BINARY_DIR})

add_test(NAME reader_toolbar_resource
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_toolbar_resource.py)

foreach(target ReaderBaseOracle)
  target_compile_options(${target} PRIVATE -UNDEBUG)
endforeach()

add_test(NAME reader_toolbar_publication
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_toolbar_owner_publication.py
    --repo ${REPO_ROOT} --archive ${XP_FFI_HOST_ARCHIVE})

add_reader_test(reader_prepaint_input
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_prepaint_input.py)

add_reader_test(reader_base_publication
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_base_publication.py)

add_reader_test(reader_close_overlay
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_close_overlay.py)

add_reader_test(reader_overlay_input
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_overlay_input.py)

add_reader_test(reader_build_popup_lifetime
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_build_popup_lifetime.py)
add_reader_test(reader_child_metadata_faults
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_child_metadata_faults.py)
add_reader_test(reader_child_section_interleaving
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_child_section_interleaving.py)
add_reader_test(reader_child_native_faults
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_child_native_faults.py)
add_reader_test(reader_clipping_store_interleaving
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_clipping_store_interleaving.py
    --repo ${REPO_ROOT})
add_reader_test(reader_loop_link_faults
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_loop_link_faults.py)
add_reader_test(reader_font_picker_admission
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_font_picker_admission.py
    --repo ${REPO_ROOT})

add_test(NAME reader_app_owned_epub
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_app_owned_epub.py
    --repo ${REPO_ROOT} --archive ${XP_FFI_HOST_ARCHIVE})

add_reader_test(reader_toc_more_admission
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_toc_more_admission.py
    --repo ${REPO_ROOT})

add_reader_test(reader_idle_projection
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_idle_projection.py)

add_reader_test(reader_overlay_view
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_overlay_view.py)

add_reader_test(reader_overlay_open
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_overlay_open.py)

add_reader_test(reader_navigation
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_navigation.py)

add_reader_test(reader_book_render
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_render.py)

add_reader_test(reader_book_render_release
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_render.py --release-log)

add_reader_test(reader_recovery
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_recovery.py)

add_reader_test(reader_bookmark_parent
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_bookmark_parent.py)
add_test(NAME reader_bookmark_parent_release
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_bookmark_parent.py --release-log)

add_reader_test(reader_bookmark_section_drop
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_bookmark_parent.py --section-drop)

add_reader_test(reader_clipping_parent
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_clipping_parent.py)
add_reader_test(reader_clipping_parent_release
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_clipping_parent.py --release-log)

add_reader_test(reader_view_values
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_view_values.py)

add_reader_test(reader_book_lifetime
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_lifetime.py)

add_reader_test(reader_book_lifetime_release
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_lifetime.py --release-log)

add_test(NAME reader_build_policy
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_build_policy.py)

add_test(NAME reader_build_policy_release
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_build_policy.py --release-log)

# This historical trace includes duplicate size callbacks, absent from the shipping catalog.
add_reader_test(reader_settings_parent_catalog_off
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_reader_settings.py)

add_reader_test(reader_child_parent
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_child_parent.py --archive-on ${XP_READER_ARCHIVE_strips})

add_reader_test(reader_child_parent_release
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_child_parent.py --archive-on ${XP_READER_ARCHIVE_strips} --release-log)

add_reader_test(reader_menu_parent
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_menu_parent.py --archive-on ${XP_READER_ARCHIVE_strips})

add_reader_test(reader_menu_parent_release
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_menu_parent.py --archive-on ${XP_READER_ARCHIVE_strips} --release-log)

add_reader_test(reader_projection
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_projection.py)

add_reader_test(reader_failed_scene
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_failed_scene_owner.py
    --repo ${REPO_ROOT} --archive ${XP_FFI_HOST_ARCHIVE})

add_test(NAME reader_input_bridge
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_input_bridge.py)

add_reader_test(reader_render_completion
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_render_completion.py)

add_reader_test(reader_read_folder
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_read_folder.py)

add_reader_test(reader_overlay_helpers
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_helpers.py
    --reference ${CMAKE_CURRENT_SOURCE_DIR}/helper_reference --mode overlay)

add_reader_test(reader_refresh_orientation_helpers
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_helpers.py
    --reference ${CMAKE_CURRENT_SOURCE_DIR}/helper_reference --mode refresh-orientation)

add_reader_test(reader_link_hit_helper
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_link_text_helpers.py --mode link-hit)

add_reader_test(reader_summary_helper
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_link_text_helpers.py --mode sanitize)

add_reader_test(reader_position_helper
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_position_session.py)

add_test(NAME reader_popup_resource
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_popup_resource.py)

add_reader_test(reader_menu_confirm_admission
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_menu_confirm_admission.py --archive-on ${XP_READER_ARCHIVE_strips}
    --archive ${XP_FFI_HOST_ARCHIVE})

add_reader_test(reader_app_epub_a1
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_app_epub_a1.py
    --repo ${REPO_ROOT} --archive-off ${XP_FFI_HOST_ARCHIVE} --archive-on ${XP_READER_ARCHIVE_strips})

add_reader_test(reader_app_epub_results
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_app_results.py
    --repo ${REPO_ROOT} --archive ${XP_FFI_HOST_ARCHIVE} --mutants)

add_reader_test(reader_child_handle_composition
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_child_handle_composition.py
    --archive ${XP_FFI_HOST_ARCHIVE} --mutants)

add_test(NAME reader_stack_boundaries
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_stack_boundaries.py)

add_test(NAME reader_app_routing
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_app_routing.py
    --repo ${REPO_ROOT} --archive ${XP_FFI_HOST_ARCHIVE})

add_test(NAME reader_book_resources
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_resource.py)

add_test(NAME reader_book_cache
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_cache.py)

add_test(NAME reader_book_scratch
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_scratch.py)

add_test(NAME reader_zip_transcript
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_zip_transcript.py)
add_test(NAME reader_book_zip
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_zip.py)

add_test(NAME reader_book_writer
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_writer.py)

add_test(NAME reader_book_package
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_package.py)

add_test(NAME reader_book_css
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_css.py)

add_test(NAME reader_book_open
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_open.py)

add_test(NAME reader_book_txt
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_txt.py)

add_test(NAME reader_book_items
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_items.py)

add_test(NAME reader_book_css_files
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_css_files.py)

option(XP_TEST_REQUIRE_ESP_COMPILERS "Require the C3 and S3 compilers for the CSS order test" OFF)
if(XP_TEST_REQUIRE_ESP_COMPILERS)
  set(css_target_order_flag --require-target-order)
else()
  set(css_target_order_flag --target-order)
endif()
add_test(NAME reader_book_css_target_order
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_css_files.py ${css_target_order_flag})
set_tests_properties(reader_book_css_target_order PROPERTIES LABELS esp-toolchains SKIP_RETURN_CODE 77)

add_test(NAME reader_book_load
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_load.py --success-only)
add_test(NAME reader_sync_book
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_sync_book.py)
add_test(NAME reader_book_load_routes
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_load_routes.py)
add_test(NAME reader_book_load_oom
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_load_oom.py)

add_test(NAME reader_book_facade
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_facade.py)
add_test(NAME reader_book_section
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_section.py
    --archive ${XP_FFI_HOST_ARCHIVE})

add_test(NAME reader_book_text_consumers
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_text.py)

add_test(NAME reader_section_records
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_section_records.py)

add_test(NAME reader_section_storage
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_section_storage.py)

add_reader_test(reader_section_driver
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_section_driver.py)

add_test(NAME reader_settings_records
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_reader_records.py)

add_test(NAME reader_section_render_spec
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_render_spec.py)

add_test(NAME reader_text_reference_failure
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_book_lifetime.py --text-reference-failure)

if(COMMAND xp_test_lanes)
  xp_test_lanes()
endif()

set_property(TEST reader_settings_parent_catalog_off reader_settings_parent_catalog_off_mutations APPEND PROPERTY ENVIRONMENT
  "XP_TEST_CATALOG_OFF_ARCHIVE=${XP_READER_ARCHIVE_catalog_off}")

set_property(TEST reader_build_popup_lifetime reader_build_popup_lifetime_mutations APPEND PROPERTY ENVIRONMENT
  "XP_TEST_RUST_ARCHIVE=${XP_READER_ARCHIVE_app}")
