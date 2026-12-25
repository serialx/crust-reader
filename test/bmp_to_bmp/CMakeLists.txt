# The Rust BMP reader against the C++ of 6d07ff598: same rows, file calls, heap
# blocks, log lines and errors. The parts are separate tests so they run together.
# The pinned files keep their names, so they need their own include path.
add_library(bitmap_parent OBJECT diff/parent.cpp reference/Bitmap.cpp reference/Quantize.cpp
  reference/BmpToBmpConverter.cpp)
target_include_directories(bitmap_parent PRIVATE diff/stubs reference ${REPO_ROOT}/lib/GfxRenderer
  ${REPO_ROOT}/lib/Memory ${REPO_ROOT}/lib/GifSupport)
target_compile_definitions(bitmap_parent PRIVATE Bitmap=ParentBitmap CROSSPOINT_ACCELERATED_IMAGES=0)
add_executable(BitmapReaderDiff diff/main.cpp diff/rust.cpp $<TARGET_OBJECTS:bitmap_parent>
  ${REPO_ROOT}/lib/GfxRenderer/Bitmap.cpp)
target_include_directories(BitmapReaderDiff BEFORE PRIVATE diff/stubs)
target_include_directories(BitmapReaderDiff PRIVATE ${REPO_ROOT}/lib/GfxRenderer ${REPO_ROOT}/lib/Memory)
target_compile_definitions(BitmapReaderDiff PRIVATE XP_FFI_HOST_BLOCK_HOOK CROSSPOINT_ACCELERATED_IMAGES=0)
target_link_libraries(BitmapReaderDiff PRIVATE crosspoint_test_common)
foreach(part IN ITEMS "rows 1" "rows 2" "rows 4" "rows 8" "rows 24" "rows 32" sizes large
    "damaged 0" "damaged 1" "damaged 2" "damaged 3" memory "converted 1" "converted 2"
    "converted 4" "converted 8" "converted 24" "converted 32" "converted-damage 0" "converted-damage 1")
  separate_arguments(part_args UNIX_COMMAND "${part}")
  add_test(NAME "BitmapReaderDiff ${part}" COMMAND BitmapReaderDiff ${part_args})
endforeach()

# The reader with the ESP32-S3 image kernels. Host models stand in for the assembly.
set(BMP_S3_TARGET "${CMAKE_BINARY_DIR}/bmp-s3-target")
set(BMP_S3_ARCHIVE "${BMP_S3_TARGET}/${XP_FFI_HOST_TRIPLE}/release/libxp_ffi.a")
add_custom_target(bmp_s3_archive_build
  COMMAND ${CMAKE_COMMAND} -E env --unset=MAKEFLAGS --unset=MFLAGS --unset=CARGO_MAKEFLAGS "CARGO_TARGET_DIR=${BMP_S3_TARGET}"
    ${XP_FFI_HOST_PROFILE} ${XP_FFI_CARGO} build --manifest-path ${XP_FFI_HOST_WORKSPACE}/Cargo.toml
    -p xp-ffi --release --locked --target ${XP_FFI_HOST_TRIPLE} --features "${XP_FFI_HOST_FEATURES},s3-images"
  BYPRODUCTS ${BMP_S3_ARCHIVE}
  VERBATIM)
add_dependencies(bmp_s3_archive_build xp_ffi_host_build)

foreach(variant IN ITEMS Default C3Enabled S3Model)
  if(variant STREQUAL "Default")
    set(target BmpToBmpTest)
    set(prefix "")
  else()
    set(target BitmapRow${variant}Test)
    set(prefix "${variant}.")
  endif()
  add_executable(${target} BitmapGrayRowTest.cpp BitmapPackedRowTest.cpp BitmapBgrRowTest.cpp reference/Quantize.cpp
    ${REPO_ROOT}/lib/GfxRenderer/Bitmap.cpp
    ${REPO_ROOT}/lib/ImageOps/src/Indexed.cpp
    ${REPO_ROOT}/lib/ImageOps/src/Rgb24.cpp)
  target_include_directories(${target} PRIVATE
    ${REPO_ROOT}/test/chapter_html_slim_parser/stubs
    ${REPO_ROOT}/lib/GfxRenderer
    ${REPO_ROOT}/lib/Memory
    ${REPO_ROOT}/lib/ImageOps/include)
  target_compile_definitions(${target} PRIVATE BMP_ROW_TEST_VARIANT="${variant}")
  if(variant STREQUAL "Default")
    target_sources(${target} PRIVATE BmpToBmpTest.cpp)
    target_compile_definitions(${target} PRIVATE XP_FFI_HOST_BLOCK_HOOK)
    target_include_directories(${target} BEFORE PRIVATE ${REPO_ROOT}/test/gif_support/stubs)
    target_include_directories(${target} PRIVATE
      ${REPO_ROOT}/lib/GifSupport
      ${REPO_ROOT}/lib/Memory)
  elseif(variant STREQUAL "C3Enabled")
    target_compile_definitions(${target} PRIVATE CONFIG_IDF_TARGET_ESP32S3=0
      CROSSPOINT_ACCELERATED_IMAGES=1 BMP_ROW_TEST_FULL)
  else()
    target_compile_definitions(${target} PRIVATE CONFIG_IDF_TARGET_ESP32S3=1)
    target_sources(${target} PRIVATE ${REPO_ROOT}/test/image_ops/indexed_model.cpp
      ${REPO_ROOT}/test/image_ops/rgb24_model.cpp ${REPO_ROOT}/test/image_ops/image_ops_model.cpp
      ${REPO_ROOT}/test/image_ops/tile_planes_model.cpp)
  endif()
  if(variant STREQUAL "Default")
    target_link_libraries(${target} PRIVATE crosspoint_test_common GTest::gtest_main)
  else()
    # crosspoint_test_common without its archive.
    add_dependencies(${target} bmp_s3_archive_build xp_ffi_host_i18n)
    target_sources(${target} PRIVATE ${REPO_ROOT}/test/cmake/xp_ffi_host.cpp
      ${REPO_ROOT}/lib/GfxRenderer/ImagePackedWriter.cpp ${REPO_ROOT}/lib/ImageOps/src/BayerDither.cpp
      ${REPO_ROOT}/lib/ImageOps/src/TilePlanes.cpp)
    target_compile_definitions(${target} PRIVATE XP_IMAGE_KERNEL_TEST
      $<TARGET_PROPERTY:xp_ffi_host,INTERFACE_COMPILE_DEFINITIONS>)
    target_include_directories(${target} PRIVATE ${REPO_ROOT} ${REPO_ROOT}/lib
      $<TARGET_PROPERTY:xp_ffi_host,INTERFACE_INCLUDE_DIRECTORIES>)
    target_link_libraries(${target} PRIVATE GTest::gtest_main ${BMP_S3_ARCHIVE})
  endif()
  gtest_discover_tests(${target} TEST_PREFIX "${prefix}")
endforeach()
add_test(NAME SleepCoverCacheFlow COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/cache_flow.py)
