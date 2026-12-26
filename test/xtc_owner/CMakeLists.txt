cmake_minimum_required(VERSION 3.20)
if(CMAKE_SOURCE_DIR STREQUAL CMAKE_CURRENT_SOURCE_DIR)
  project(xtc_owner LANGUAGES C CXX)
  set(CMAKE_CXX_STANDARD 20)
  get_filename_component(REPO_ROOT "../.." ABSOLUTE)
  enable_testing()
  include(${REPO_ROOT}/test/cmake/xp_ffi_host.cmake)
endif()
find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_executable(XtcOwnerContract Contract.cpp
  ${REPO_ROOT}/lib/Xtc/Xtc/XtcParser.cpp ${REPO_ROOT}/lib/Xtc/Xtc/RustXtcParser.cpp)
target_include_directories(XtcOwnerContract PRIVATE stubs ${REPO_ROOT}/test/book_io/stubs ${REPO_ROOT}/lib/Xtc)
target_link_libraries(XtcOwnerContract PRIVATE xp_ffi_host)
add_test(NAME xtc_owner_contract COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run.py $<TARGET_FILE:XtcOwnerContract>)
include(${CMAKE_CURRENT_SOURCE_DIR}/../cmake/rust_test.cmake)
xp_rust_test(xtc_owner_rust ${CMAKE_CURRENT_SOURCE_DIR}/rust/Cargo.toml
  DOCS ARGS --offline --locked)
xp_rust_test(xtc_owner_resident ${CMAKE_CURRENT_SOURCE_DIR}/resident/Cargo.toml ARGS --offline --locked)
add_test(NAME xtc_owner_oracle_negative COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/oracle_negative.py $<TARGET_FILE:XtcOwnerContract>)
add_executable(XtcOwnerAbi Abi.c)
target_include_directories(XtcOwnerAbi PRIVATE ${REPO_ROOT}/rust/crates/xp-ffi/include)
add_test(NAME xtc_owner_c_abi COMMAND XtcOwnerAbi)
add_test(NAME xtc_owner_oracle_integrity COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/oracle_integrity.py)
add_executable(XtcOwnerSwitch Switch.cpp)
target_include_directories(XtcOwnerSwitch PRIVATE ${REPO_ROOT}/test/book_io/stubs ${REPO_ROOT}/lib/Xtc ${REPO_ROOT}/rust/crates/xp-ffi/include)
add_test(NAME xtc_owner_switch COMMAND XtcOwnerSwitch)
set(xtc_tools ${CMAKE_CURRENT_BINARY_DIR}/boundary-tools)
add_custom_target(xtc_boundary_tool ALL
  COMMAND ${XP_FFI_CARGO} build --offline --locked --manifest-path ${CMAKE_CURRENT_SOURCE_DIR}/rust/Cargo.toml
    --bin xtc-boundary --bin xtc-paths --target-dir ${xtc_tools} VERBATIM)
add_test(NAME xtc_owner_boundaries COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/boundary.py --out ${CMAKE_CURRENT_BINARY_DIR}/boundaries
  --binary ${xtc_tools}/debug/xtc-boundary)

add_executable(XtcFileFaults Files.cpp ../xtc_diff/reference/XtcParser.cpp
  ${REPO_ROOT}/lib/Xtc/Xtc.cpp ${REPO_ROOT}/lib/Xtc/Xtc/RustXtcParser.cpp
  ${REPO_ROOT}/lib/GfxRenderer/BitmapHelpers.cpp)
target_include_directories(XtcFileFaults PRIVATE ../book_io/stubs ../xtc_diff/stubs
  ${REPO_ROOT}/lib/Xtc ${REPO_ROOT}/lib/GfxRenderer)
target_link_libraries(XtcFileFaults PRIVATE xp_ffi_host)
add_dependencies(XtcFileFaults xtc_boundary_tool)
add_test(NAME xtc_owner_file_faults COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/files.py
  $<TARGET_FILE:XtcFileFaults> ${xtc_tools}/debug/xtc-paths)
