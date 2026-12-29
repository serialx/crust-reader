# The shaping service of the firmware (rust/), with its native calls and the
# real flash cache. One binary per fake "spiffs" partition: CrossPoint's layout,
# and one too small for two slots. The third is a board with PSRAM, which never
# touches the partition. Expected texts come from the C++ reference shaper.
find_program(XP_TEST_CARGO cargo REQUIRED)
# Check the actual inputs before the linker can skip an archive member. This
# directory only links the three shaping programs. Keep the normal link rule.
set(check "${CMAKE_CURRENT_SOURCE_DIR}/check_symbols.py")
list(PREPEND CMAKE_CXX_LINK_EXECUTABLE
  "\"${Python3_EXECUTABLE}\" \"${check}\" \"${XP_TEST_NM}\" <OBJECTS> <LINK_LIBRARIES>")
foreach(variant IN ITEMS "Flash;0x360000" "NoFlash;0x40000" "Psram;0x360000")
  list(GET variant 0 name)
  list(GET variant 1 size)
  set(target FontShapingTest${name})
  set(features)
  if(name STREQUAL "Psram")
    set(features --features psram,vector-fonts)
  endif()
  set(cargo_dir ${CMAKE_CURRENT_BINARY_DIR}/${name})
  set(archive ${cargo_dir}/debug/libfont_shaping_test.a)
  add_custom_target(${target}_rust
    COMMAND ${XP_TEST_CARGO} build --offline --locked --manifest-path ${CMAKE_CURRENT_SOURCE_DIR}/rust/Cargo.toml
            --target-dir ${cargo_dir} ${features}
    BYPRODUCTS ${archive} VERBATIM)
  add_executable(${target}
    FontShapingTest.cpp
    ${REPO_ROOT}/src/FontShaping.cpp
    ${REPO_ROOT}/lib/EpdFont/FlashBlobCache.cpp
    ${SHAPER_REFERENCE}/ComplexShaper.cpp
    ${SHAPER_REFERENCE}/Utf8Host.cpp
    ${OT_SHAPER_SOURCES}
  )
  # The shaping archive already contains xp-core. Use the host allocator
  # bindings without pulling in a second copy via crosspoint_test_common.
  add_dependencies(${target} ${target}_rust xp_ffi_host_i18n)
  target_sources(${target} PRIVATE $<TARGET_PROPERTY:xp_ffi_host,INTERFACE_SOURCES>)
  set_property(TARGET ${target} APPEND PROPERTY LINK_DEPENDS "${check}")
  target_compile_options(${target} PRIVATE -Wall -Wextra -pedantic)
  target_include_directories(${target} PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}/stubs
    ${CMAKE_CURRENT_SOURCE_DIR}/../complex_shaper/stubs
    ${SHAPER_REFERENCE}
    ${OT_SHAPER_INCLUDE_DIR}
    ${REPO_ROOT}/lib/EpdFont
    ${REPO_ROOT}/lib/Utf8
    ${REPO_ROOT}/rust/crates/xp-ffi/include
    ${REPO_ROOT}
    ${REPO_ROOT}/lib
    $<TARGET_PROPERTY:xp_ffi_host,INTERFACE_INCLUDE_DIRECTORIES>
  )
  target_compile_definitions(${target} PRIVATE
    FAKE_FLASH_SIZE=${size}u
    SHAPING_FIXTURE_DIR="${CMAKE_CURRENT_SOURCE_DIR}/../complex_shaper/data"
  )
  if(name STREQUAL "Psram")
    target_compile_definitions(${target} PRIVATE BOARD_HAS_PSRAM)
  else()
    target_compile_definitions(${target} PRIVATE FLASH_BLOB_CACHE_EXTERNAL_BACKEND)
  endif()
  target_link_libraries(${target} PRIVATE ${archive} GTest::gtest_main ${CMAKE_DL_LIBS})
  gtest_discover_tests(${target} TEST_PREFIX "${name}.")
endforeach()
