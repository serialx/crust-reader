cmake_minimum_required(VERSION 3.16)
if(CMAKE_SOURCE_DIR STREQUAL CMAKE_CURRENT_SOURCE_DIR)
  project(sdfont_pool_diff C CXX)
  set(CMAKE_CXX_STANDARD 20)
  get_filename_component(REPO_ROOT "../.." ABSOLUTE)
  include(${REPO_ROOT}/test/cmake/xp_ffi_host.cmake)
  enable_testing()
endif()
foreach(variant IN ITEMS reference candidate)
  if(variant STREQUAL reference)
    set(font_dir ${CMAKE_CURRENT_SOURCE_DIR}/reference)
  else()
    set(font_dir ${REPO_ROOT}/test/sdfont_legacy)
  endif()
  add_executable(sdpool_${variant} Trace.cpp ${font_dir}/SdCardFont.cpp
    ${REPO_ROOT}/lib/EpdFont/EpdFont.cpp ${REPO_ROOT}/lib/Utf8/Utf8.cpp)
  target_include_directories(sdpool_${variant} PRIVATE ${font_dir}
    ${CMAKE_CURRENT_SOURCE_DIR}/stubs ${REPO_ROOT}/test/sd_card_font/stubs
    ${REPO_ROOT}/test/sdfont_legacy ${REPO_ROOT}/lib/EpdFont ${REPO_ROOT}/lib/Utf8 ${REPO_ROOT}/lib/Memory)
  target_link_libraries(sdpool_${variant} PRIVATE xp_ffi_host)
  target_compile_options(sdpool_${variant} PRIVATE -O2 -fno-exceptions)
  if(variant STREQUAL candidate)
    # The observer reads existing private slots; no hook enters the Rust implementation.
    target_compile_options(sdpool_${variant} PRIVATE -fno-access-control)
    target_compile_definitions(sdpool_${variant} PRIVATE SDPOOL_RELOCATION_TRACE=1)
  endif()
endforeach()
find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_test(NAME SdFontPoolDifferential COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run.py
  --build-dir $<TARGET_FILE_DIR:sdpool_candidate>)

if(COMMAND xp_test_lanes)
  xp_test_lanes(HISTORICAL SdFontPoolDifferential BINARIES sdpool_reference sdpool_candidate)
endif()
