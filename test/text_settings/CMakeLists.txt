find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_test(NAME text_settings_widgets COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run.py)
include(${CMAKE_CURRENT_SOURCE_DIR}/../cmake/xp_ffi_host.cmake)
add_executable(text_settings_abi Abi.cpp)
target_link_libraries(text_settings_abi PRIVATE xp_ffi_host)
add_test(NAME text_settings_abi COMMAND text_settings_abi)

add_test(NAME text_settings_routing COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_routing.py)

set_property(TEST text_settings_widgets text_settings_routing APPEND PROPERTY ENVIRONMENT
  "XP_TEST_RUST_ARCHIVE=${XP_READER_ARCHIVE_app}")

set(owner "${CMAKE_CURRENT_BINARY_DIR}/owner")
add_custom_target(text_settings_owner ALL
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/owner.py "${owner}"
  BYPRODUCTS "${owner}/target/release/libxp_ffi.a" VERBATIM)
set_property(TEST text_settings_routing APPEND PROPERTY ENVIRONMENT
  "XP_TEST_TEXT_ARCHIVE=${owner}/target/release/libxp_ffi.a")
