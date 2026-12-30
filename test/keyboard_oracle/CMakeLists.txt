find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_test(NAME keyboard_cpp_oracle
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_oracle.py)
add_test(NAME keyboard_rust_differential COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run_diff.py ${CMAKE_CURRENT_BINARY_DIR}/diff)
add_executable(keyboard_abi abi.cpp ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp)
target_include_directories(keyboard_abi PRIVATE ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/include)
target_compile_options(keyboard_abi PRIVATE -UNDEBUG)
target_link_libraries(keyboard_abi PRIVATE xp_ffi_host)
add_test(NAME keyboard_abi COMMAND keyboard_abi)
get_target_property(KEYBOARD_RENDER_SOURCES UiSceneTarget SOURCES)
list(REMOVE_ITEM KEYBOARD_RENDER_SOURCES UiSceneTarget.cpp)
list(TRANSFORM KEYBOARD_RENDER_SOURCES PREPEND "${REPO_ROOT}/test/text_golden/" REGEX "^[^/]")
set(KEYBOARD_INSTRUMENTED ${CMAKE_CURRENT_BINARY_DIR}/instrumented)
add_custom_command(OUTPUT ${KEYBOARD_INSTRUMENTED}/keyboard-paint.inc ${KEYBOARD_INSTRUMENTED}/keyboard-field.inc
 COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/target_instrument.py ${REPO_ROOT} ${KEYBOARD_INSTRUMENTED}
 DEPENDS target_instrument.py ${REPO_ROOT}/src/activities/util/KeyboardEntryActivity.cpp VERBATIM)
add_executable(KeyboardTarget KeyboardTarget.cpp ${KEYBOARD_INSTRUMENTED}/keyboard-paint.inc ${KEYBOARD_RENDER_SOURCES})
target_include_directories(KeyboardTarget PRIVATE ${KEYBOARD_INSTRUMENTED} ${REPO_ROOT}/test/text_golden $<TARGET_PROPERTY:UiSceneTarget,INCLUDE_DIRECTORIES>)
target_compile_definitions(KeyboardTarget PRIVATE $<TARGET_PROPERTY:UiSceneTarget,COMPILE_DEFINITIONS>)
target_compile_options(KeyboardTarget PRIVATE $<TARGET_PROPERTY:UiSceneTarget,COMPILE_OPTIONS> -UNDEBUG)
target_link_options(KeyboardTarget PRIVATE $<TARGET_PROPERTY:UiSceneTarget,LINK_OPTIONS>)
target_link_libraries(KeyboardTarget PRIVATE ScreenBandChrome simple_compare_host)
add_test(NAME keyboard_strip_target COMMAND KeyboardTarget)
add_custom_command(OUTPUT ${KEYBOARD_INSTRUMENTED}/keyboard-allocation.inc ${KEYBOARD_INSTRUMENTED}/keyboard-arena.inc
 COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/allocation_instrument.py ${REPO_ROOT} ${KEYBOARD_INSTRUMENTED}/keyboard-allocation.inc
 DEPENDS allocation_instrument.py native_oracle/KeyboardEntryActivity.cpp.txt native_oracle/KeyboardEntryActivity.h.txt VERBATIM)
add_executable(KeyboardAllocation Allocation.cpp ${KEYBOARD_INSTRUMENTED}/keyboard-allocation.inc)
target_include_directories(KeyboardAllocation PRIVATE ${KEYBOARD_INSTRUMENTED})
target_compile_options(KeyboardAllocation PRIVATE -UNDEBUG)
target_link_libraries(KeyboardAllocation PRIVATE xp_ffi_host)
add_test(NAME keyboard_allocation COMMAND KeyboardAllocation)
add_executable(KeyboardTouch Touch.cpp ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp)
target_include_directories(KeyboardTouch PRIVATE ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/include)
target_compile_options(KeyboardTouch PRIVATE -UNDEBUG)
target_link_libraries(KeyboardTouch PRIVATE xp_ffi_host)
add_test(NAME keyboard_touch COMMAND KeyboardTouch)

add_custom_command(OUTPUT ${KEYBOARD_INSTRUMENTED}/keyboard-layout-bindings.inc
 COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/layout_instrument.py ${REPO_ROOT} ${KEYBOARD_INSTRUMENTED}/keyboard-layout-bindings.inc
 DEPENDS layout_instrument.py ${REPO_ROOT}/src/activities/util/KeyboardEntryActivity.cpp ${REPO_ROOT}/src/activities/util/KeyboardLayoutSet.h VERBATIM)
foreach(target keyboard_abi KeyboardTarget KeyboardTouch)
 target_sources(${target} PRIVATE ${KEYBOARD_INSTRUMENTED}/keyboard-layout-bindings.inc)
 target_include_directories(${target} PRIVATE ${KEYBOARD_INSTRUMENTED} ${XP_FFI_HOST_I18N_DIR})
endforeach()
add_test(NAME keyboard_mapping COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/mapping.py ${XP_FFI_HOST_ARCHIVE})
add_test(NAME keyboard_routed_input COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/routed_input.py ${XP_FFI_HOST_ARCHIVE})

include(${CMAKE_CURRENT_SOURCE_DIR}/../cmake/rust_test.cmake)
xp_rust_test(keyboard_parent_stack ${CMAKE_CURRENT_SOURCE_DIR}/rust/Cargo.toml
  ARGS --offline --test parent_stack)

if(COMMAND xp_test_lanes)
  xp_test_lanes(HISTORICAL keyboard_cpp_oracle)
endif()
