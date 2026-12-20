add_test(NAME reader_harden
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run.py
    ${XP_READER_SHIPPING_ARGS} --build ${CMAKE_CURRENT_BINARY_DIR}/harden)

add_test(NAME reader_harden_build_failure
  COMMAND ${CMAKE_COMMAND} -E env XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_build_failure.py)

add_test(NAME reader_harden_menu_failure
  COMMAND ${CMAKE_COMMAND} -E env XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_menu_failure.py)

add_test(NAME reader_harden_sync_metadata_failure
  COMMAND ${CMAKE_COMMAND} -E env XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_sync_metadata_failure.py)

add_test(NAME reader_harden_chapter_recovery
  COMMAND ${CMAKE_COMMAND} -E env XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_chapter_recovery.py)

add_test(NAME reader_harden_forced_break
  COMMAND ${CMAKE_COMMAND} -E env XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_forced_break.py)

add_test(NAME reader_harden_cosmetic_failure
  COMMAND ${CMAKE_COMMAND} -E env XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_cosmetic_failure.py)

add_test(NAME reader_status_unknown_progress
  COMMAND ${CMAKE_COMMAND} -E env XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_status_failure.py)

add_test(NAME reader_harden_recovery_input
  COMMAND ${CMAKE_COMMAND} -E env XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_recovery_input.py)

add_test(NAME reader_harden_recovery_back
  COMMAND ${CMAKE_COMMAND} -E env XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_recovery_back.py)

# Use the shipping app layout and the real screenshot loans with strict fake devices.
add_executable(screenshot_capture screenshot/Capture.cpp
  ${REPO_ROOT}/src/util/ScreenshotUtil.cpp ${REPO_ROOT}/src/util/ScreenshotBands.cpp
  ${REPO_ROOT}/test/cmake/xp_ffi_host.cpp)
target_compile_options(screenshot_capture PRIVATE -UXP_APP_TEST -UNDEBUG)
target_compile_definitions(screenshot_capture PRIVATE XP_FFI_HOST_CSS_FAULT_INJECTION FREEINK_DRIVER_UC8253_X3=1 CONFIG_IDF_TARGET_ESP32C3=1)
target_include_directories(screenshot_capture PRIVATE screenshot ${REPO_ROOT}/src/util
  ${REPO_ROOT}/lib/Memory ${REPO_ROOT}/test/chapter_html_slim_parser/stubs ${REPO_ROOT}/rust/crates/xp-ffi/include)
# The shipping archive also contains unrelated device-only socket and radio leaves.
if(APPLE)
  target_link_options(screenshot_capture PRIVATE LINKER:-dead_strip)
elseif(UNIX)
  target_link_options(screenshot_capture PRIVATE LINKER:--gc-sections)
endif()
target_link_libraries(screenshot_capture PRIVATE ${XP_READER_ARCHIVE_shipping})
add_dependencies(screenshot_capture xp_reader_archive_shipping)
add_test(NAME screenshot_capture COMMAND screenshot_capture)
