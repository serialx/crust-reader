find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_test(NAME ui_utility_cpp_goldens COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_oracle.py)
get_target_property(UTILITY_RENDERER_SOURCES TextGolden SOURCES)
list(FILTER UTILITY_RENDERER_SOURCES EXCLUDE REGEX "TextGolden.cpp$")
set_source_files_properties(${CMAKE_BINARY_DIR}/text_golden/instrumented/GfxRenderer.cpp
  ${CMAKE_BINARY_DIR}/text_golden/instrumented/RustUiRenderer.cpp PROPERTIES GENERATED TRUE)
include(../cmake/golden_fonts.cmake)
add_executable(UiUtilityPixels pixels.cpp ${UTILITY_RENDERER_SOURCES}
  ${CMAKE_BINARY_DIR}/text_golden/instrumented/RustUiRenderer.cpp
  ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp)
use_golden_fonts(UiUtilityPixels pixels.cpp)
target_include_directories(UiUtilityPixels PRIVATE $<TARGET_PROPERTY:TextGolden,INCLUDE_DIRECTORIES>
  ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/include ${REPO_ROOT}/test/text_golden)
target_compile_definitions(UiUtilityPixels PRIVATE $<TARGET_PROPERTY:TextGolden,COMPILE_DEFINITIONS>)
target_compile_options(UiUtilityPixels PRIVATE $<TARGET_PROPERTY:TextGolden,COMPILE_OPTIONS> -UNDEBUG)
target_link_options(UiUtilityPixels PRIVATE $<TARGET_PROPERTY:TextGolden,LINK_OPTIONS>)
target_link_libraries(UiUtilityPixels PRIVATE simple_compare_host ScreenBandChrome)

add_dependencies(UiUtilityPixels TextGolden)
add_test(NAME ui_utility_cpp_pixels COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/pixels.py $<TARGET_FILE:UiUtilityPixels> cpp)

target_compile_definitions(UiUtilityPixels PRIVATE UI_UTILITY_CANDIDATE=1)
add_test(NAME ui_utility_rust_pixels COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/pixels.py $<TARGET_FILE:UiUtilityPixels> rust)
set(UTILITY_PARENT_COPY ${CMAKE_CURRENT_BINARY_DIR}/parents)
execute_process(COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/prepare_parents.py ${UTILITY_PARENT_COPY}
  COMMAND_ERROR_IS_FATAL ANY)
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS
  ${CMAKE_CURRENT_SOURCE_DIR}/native_oracle/UtilityActivity.cpp.txt
  ${CMAKE_CURRENT_SOURCE_DIR}/native_oracle/IntervalSelectionActivity.cpp.txt
  ${REPO_ROOT}/test/ui_runtime/native_oracle/ActivityManager.cpp.txt
  ${REPO_ROOT}/src/MappedInputManager.cpp
  ${CMAKE_CURRENT_SOURCE_DIR}/parents.cpp ${CMAKE_CURRENT_SOURCE_DIR}/prepare_parents.py)
add_executable(UiUtilityParents ${UTILITY_PARENT_COPY}/parents.cpp ${UTILITY_PARENT_COPY}/RustActivityAdapter.cpp)
target_include_directories(UiUtilityParents PRIVATE ${UTILITY_PARENT_COPY})
target_link_libraries(UiUtilityParents PRIVATE xp_ffi_host)
target_compile_options(UiUtilityParents PRIVATE -UNDEBUG)
add_test(NAME ui_utility_parents COMMAND UiUtilityParents)

add_test(NAME ui_utility_native_sources COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/native_sources.py)
add_test(NAME ui_utility_frontlight_output COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_frontlight_output.py)
add_test(NAME ui_utility_library_rejection COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/library_rejection.py ${XP_FFI_HOST_ARCHIVE})
