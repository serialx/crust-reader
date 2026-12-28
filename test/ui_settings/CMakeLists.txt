find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_test(NAME ui_settings_port COMMAND ${Python3_EXECUTABLE} ${REPO_ROOT}/test/settings_port/run.py)
add_test(NAME ui_settings_theme_tokens COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_theme_tokens.py)
add_test(NAME ui_settings_theme_selection COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_theme_selection.py)
add_test(NAME ui_settings_theme_replacement COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_theme_replacement.py)
get_target_property(SETTINGS_RENDER_SOURCES UiSceneTarget SOURCES)
list(REMOVE_ITEM SETTINGS_RENDER_SOURCES UiSceneTarget.cpp)
list(TRANSFORM SETTINGS_RENDER_SOURCES PREPEND "${REPO_ROOT}/test/text_golden/" REGEX "^[^/]")
include(../cmake/golden_fonts.cmake)
add_executable(SettingsTarget SettingsTarget.cpp
  ${SETTINGS_RENDER_SOURCES})
use_golden_fonts(SettingsTarget SettingsTarget.cpp)
target_include_directories(SettingsTarget PRIVATE ${CMAKE_CURRENT_BINARY_DIR} ${REPO_ROOT}/test/text_golden $<TARGET_PROPERTY:UiSceneTarget,INCLUDE_DIRECTORIES>)
target_compile_definitions(SettingsTarget PRIVATE $<TARGET_PROPERTY:UiSceneTarget,COMPILE_DEFINITIONS>)
target_compile_options(SettingsTarget PRIVATE $<TARGET_PROPERTY:UiSceneTarget,COMPILE_OPTIONS> -UNDEBUG)
target_link_options(SettingsTarget PRIVATE $<TARGET_PROPERTY:UiSceneTarget,LINK_OPTIONS>)
target_link_libraries(SettingsTarget PRIVATE ScreenBandChromeX3 simple_compare_host fixture_list_view)
add_test(NAME ui_settings_pixels COMMAND SettingsTarget)
add_test(NAME ui_settings_russian_preview COMMAND SettingsTarget)
set_tests_properties(ui_settings_russian_preview PROPERTIES ENVIRONMENT "FBF_RUSSIAN_PREVIEW=1")
set_tests_properties(ui_settings_pixels PROPERTIES TIMEOUT 30)
add_test(NAME ui_settings_ble_bridge COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_ble_bridge.py ${XP_FFI_HOST_ARCHIVE})
add_test(NAME ui_settings_archive COMMAND ${Python3_EXECUTABLE}
  ${REPO_ROOT}/test/settings_section_wire/test_archive.py ${REPO_ROOT})

# Run the shipping libraries without the separate firmware-shell app-test harness.
add_test(NAME settings_family COMMAND ${CMAKE_COMMAND} -E env
  "CARGO_TARGET_DIR=${CMAKE_BINARY_DIR}/settings-family"
  cargo test --locked --offline -p xp-ffi-tests --no-default-features --tests
  WORKING_DIRECTORY ${REPO_ROOT}/rust)

xp_test_lanes(MUTATION ui_settings_archive)
