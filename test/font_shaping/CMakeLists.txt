# The card font loader with the real shaper and flash cache. One binary per
# fake "spiffs" partition: CrossPoint's layout, and one too small for two slots.
# The third is a board with PSRAM, which never touches the partition.
foreach(variant IN ITEMS "Flash;0x360000" "NoFlash;0x40000" "Psram;0x360000")
  list(GET variant 0 name)
  list(GET variant 1 size)
  set(target FontShapingTest${name})
  add_executable(${target}
    FontShapingTest.cpp
    ${REPO_ROOT}/src/FontShaping.cpp
    ${REPO_ROOT}/lib/EpdFont/ComplexShaper.cpp
    ${REPO_ROOT}/lib/EpdFont/FlashBlobCache.cpp
    ${REPO_ROOT}/lib/Utf8/IndicReorder.cpp
    ${REPO_ROOT}/lib/Utf8/Utf8.cpp
    ${OT_SHAPER_SOURCES}
  )
  target_include_directories(${target} PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}/stubs
    ${CMAKE_CURRENT_SOURCE_DIR}/../complex_shaper/stubs
    ${REPO_ROOT}/lib/EpdFont
    ${OT_SHAPER_INCLUDE_DIR}
    ${REPO_ROOT}/lib/Utf8
    ${REPO_ROOT}/rust/crates/xp-ffi/include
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
  target_link_libraries(${target} PRIVATE crosspoint_test_common GTest::gtest_main)
  gtest_discover_tests(${target} TEST_PREFIX "${name}.")
endforeach()
