find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_test(NAME ui_settings_theme_selection COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_theme_selection.py)
add_test(NAME ui_settings_theme_replacement COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_theme_replacement.py)
add_test(NAME ui_settings_cpp_goldens COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_oracle.py)
add_test(NAME ui_settings_interval_underlay COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_interval_underlay.py)

add_executable(settings_policy_replay PolicyReplay.cpp
  ${REPO_ROOT}/src/activities/settings/SettingsUiAbi.cpp)
target_link_libraries(settings_policy_replay PRIVATE crosspoint_test_common)
add_test(NAME ui_settings_rust_policy
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/replay.py $<TARGET_FILE:settings_policy_replay>)

get_target_property(SETTINGS_RENDER_SOURCES UiSceneTarget SOURCES)
list(REMOVE_ITEM SETTINGS_RENDER_SOURCES UiSceneTarget.cpp)
list(TRANSFORM SETTINGS_RENDER_SOURCES PREPEND "${REPO_ROOT}/test/text_golden/" REGEX "^[^/]")
add_custom_command(OUTPUT ${CMAKE_CURRENT_BINARY_DIR}/settings_rebuild_methods.inc
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/settings_rebuild_methods.py ${REPO_ROOT}
    ${CMAKE_CURRENT_BINARY_DIR}/settings_rebuild_methods.inc
  DEPENDS settings_rebuild_methods.py ${REPO_ROOT}/src/activities/settings/SettingsActivity.h ${REPO_ROOT}/src/activities/settings/SettingsActivity.cpp
    ${REPO_ROOT}/src/activities/settings/SettingsUiActivity.cpp VERBATIM)
include(../cmake/golden_fonts.cmake)
add_executable(SettingsTarget SettingsTarget.cpp RowsDuringPaint.cpp ${CMAKE_CURRENT_BINARY_DIR}/settings_rebuild_methods.inc
  ${SETTINGS_RENDER_SOURCES})
use_golden_fonts(SettingsTarget SettingsTarget.cpp)
set_source_files_properties(RowsDuringPaint.cpp PROPERTIES INCLUDE_DIRECTORIES "${CMAKE_CURRENT_SOURCE_DIR}/stubs")
target_include_directories(SettingsTarget PRIVATE ${CMAKE_CURRENT_BINARY_DIR} ${REPO_ROOT}/test/text_golden $<TARGET_PROPERTY:UiSceneTarget,INCLUDE_DIRECTORIES>)
target_compile_definitions(SettingsTarget PRIVATE $<TARGET_PROPERTY:UiSceneTarget,COMPILE_DEFINITIONS>)
target_compile_options(SettingsTarget PRIVATE $<TARGET_PROPERTY:UiSceneTarget,COMPILE_OPTIONS> -UNDEBUG)
target_link_options(SettingsTarget PRIVATE $<TARGET_PROPERTY:UiSceneTarget,LINK_OPTIONS>)
target_link_libraries(SettingsTarget PRIVATE ScreenBandChromeX3 simple_compare_host)
add_test(NAME ui_settings_pixels COMMAND SettingsTarget)
add_test(NAME ui_settings_russian_preview COMMAND SettingsTarget)
set_tests_properties(ui_settings_russian_preview PROPERTIES ENVIRONMENT "FBF_RUSSIAN_PREVIEW=1")
set_tests_properties(ui_settings_pixels PROPERTIES TIMEOUT 30)
add_test(NAME ui_settings_row_borrow COMMAND SettingsTarget)
set_tests_properties(ui_settings_row_borrow PROPERTIES ENVIRONMENT "FBF_TEST_ROW_BORROW=1" TIMEOUT 30)

add_test(NAME ui_settings_ble_bridge COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_ble_bridge.py ${XP_FFI_HOST_ARCHIVE})
add_test(NAME ui_settings_protocol COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_protocol.py ${XP_FFI_HOST_ARCHIVE})

add_test(NAME ui_settings_arena_recovery COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_recovery.py ${XP_FFI_HOST_ARCHIVE})
add_test(NAME ui_settings_section_recovery COMMAND ${Python3_EXECUTABLE}
  ${REPO_ROOT}/test/ui_runtime/gate_adoption.py ${XP_FFI_HOST_ARCHIVE} section)
set_tests_properties(ui_settings_section_recovery PROPERTIES TIMEOUT 30)
add_test(NAME ui_settings_subtitles COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_subtitles.py)

add_test(NAME ui_settings_root_native COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_root_oracle.py)

add_test(NAME ui_settings_archive COMMAND ${Python3_EXECUTABLE}
  ${REPO_ROOT}/test/settings_section_wire/test_archive.py ${REPO_ROOT})
add_test(NAME ui_settings_generation_pair COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/check_settings_generation.py ${CMAKE_BINARY_DIR})
set_tests_properties(ui_settings_generation_pair PROPERTIES TIMEOUT 180)

xp_test_lanes(MUTATION ui_settings_archive HISTORICAL ui_settings_generation_pair)

add_test(NAME ui_settings_painted_list COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_painted_list.py ${REPO_ROOT})
