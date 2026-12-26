find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_test(NAME ui_updates_original_effects
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/effects.py)
add_test(NAME ui_updates_original_widgets
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_widgets.py)

add_test(NAME ui_updates_abi COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_abi.py)
add_test(NAME ui_updates_service_parity COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/candidate_effects.py ${XP_FFI_HOST_ARCHIVE})
add_test(NAME ui_updates_firmware_flow COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_firmware_flow.py ${XP_FFI_HOST_ARCHIVE})
get_target_property(UPDATES_RENDER_SOURCES UiSceneTarget SOURCES)
list(REMOVE_ITEM UPDATES_RENDER_SOURCES UiSceneTarget.cpp)
list(TRANSFORM UPDATES_RENDER_SOURCES PREPEND "${REPO_ROOT}/test/text_golden/" REGEX "^[^/]")
add_library(ui_updates_render OBJECT ${UPDATES_RENDER_SOURCES})
target_include_directories(ui_updates_render PRIVATE $<TARGET_PROPERTY:UpdatesTarget,INCLUDE_DIRECTORIES>)
target_compile_definitions(ui_updates_render PRIVATE $<TARGET_PROPERTY:UpdatesTarget,COMPILE_DEFINITIONS>)
target_compile_options(ui_updates_render PRIVATE $<TARGET_PROPERTY:UpdatesTarget,COMPILE_OPTIONS>)
add_dependencies(ui_updates_render xp_ffi_host_i18n)
foreach(target IN ITEMS UpdatesTarget FontRowsTarget)
  add_executable(${target} ${target}.cpp $<TARGET_OBJECTS:ui_updates_render>)
  target_include_directories(${target} PRIVATE ${REPO_ROOT}/test/text_golden $<TARGET_PROPERTY:UiSceneTarget,INCLUDE_DIRECTORIES>)
  target_compile_definitions(${target} PRIVATE $<TARGET_PROPERTY:TextGolden,COMPILE_DEFINITIONS>)
  target_compile_options(${target} PRIVATE $<TARGET_PROPERTY:UiSceneTarget,COMPILE_OPTIONS> -UNDEBUG)
  target_link_options(${target} PRIVATE $<TARGET_PROPERTY:UiSceneTarget,LINK_OPTIONS>)
  target_link_libraries(${target} PRIVATE xp_ffi_host)
  add_test(NAME ui_updates_${target} COMMAND ${target})
endforeach()
add_test(NAME ui_updates_failure_bridge COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_failure_bridge.py ${XP_FFI_HOST_ARCHIVE})

add_test(NAME ui_updates_resource_bridge COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_resource_bridge.py ${XP_FFI_HOST_ARCHIVE})
add_test(NAME ui_updates_extended_effects COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_extended_effects.py ${XP_FFI_HOST_ARCHIVE})
add_test(NAME ui_updates_touch_publication COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_touch_publication.py ${XP_FFI_HOST_ARCHIVE})

add_test(NAME ui_font_retry_cache_lock COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_font_cache.py)
add_test(NAME ui_updates_canvas COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/canvas_compare.py ${XP_FFI_HOST_ARCHIVE})
add_test(NAME ui_updates_canvas_loan COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/canvas_loan.py ${XP_FFI_HOST_ARCHIVE})

add_test(NAME ui_updates_owner_trace COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/trace/verify.py ${XP_FFI_HOST_ARCHIVE})

add_test(NAME ReaderNativeFreeze COMMAND ${Python3_EXECUTABLE}
  ${REPO_ROOT}/test/native_freeze/freeze.py reader --archive ${XP_FFI_HOST_ARCHIVE}
  --build ${CMAKE_CURRENT_BINARY_DIR}/native-freeze)
