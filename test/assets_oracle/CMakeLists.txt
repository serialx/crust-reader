cmake_minimum_required(VERSION 3.16)
project(assets_oracle C CXX)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_C_STANDARD 17)
set(CMAKE_C_STANDARD_REQUIRED ON)
get_filename_component(REPO_ROOT "../.." ABSOLUTE)
set_source_files_properties(${REPO_ROOT}/test/dlg_legacy/qrcode.c PROPERTIES COMPILE_OPTIONS "-Werror=vla")
set(DECODER_SOURCE_DIR "${REPO_ROOT}/.pio/libdeps/default" CACHE PATH "Patched firmware dependencies")
include(${REPO_ROOT}/test/cmake/xp_ffi_host.cmake)
add_executable(assets_oracle Oracle.cpp
  ${REPO_ROOT}/lib/JpegToBmpConverter/JpegToBmpConverter.cpp
  ${REPO_ROOT}/lib/GfxRenderer/BitmapHelpers.cpp
  ${REPO_ROOT}/lib/Utf8/Utf8.cpp
  ${REPO_ROOT}/src/util/ScreenshotUtil.cpp
  ${REPO_ROOT}/test/dlg_legacy/QrUtils.cpp
  ${DECODER_SOURCE_DIR}/JPEGDEC/src/JPEGDEC.cpp
  ${REPO_ROOT}/test/dlg_legacy/qrcode.c)
target_compile_definitions(assets_oracle PRIVATE __LINUX__)
target_include_directories(assets_oracle PRIVATE stubs ${REPO_ROOT}/test/dlg_legacy
  ${REPO_ROOT}/test/image_golden/stubs
  ${REPO_ROOT}/test/chapter_html_slim_parser/stubs
  ${REPO_ROOT}/lib/JpegToBmpConverter ${REPO_ROOT}/lib/GfxRenderer
  ${REPO_ROOT}/lib/Memory ${REPO_ROOT}/lib/Epub/Epub/converters ${REPO_ROOT}/lib/GifSupport ${REPO_ROOT}/lib/PngDiagnostics ${REPO_ROOT}/lib/Utf8 ${REPO_ROOT}/src/util
  ${DECODER_SOURCE_DIR}/JPEGDEC/src)
target_link_libraries(assets_oracle PRIVATE xp_ffi_host)
enable_testing()
find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_test(NAME AssetsGoldens COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run.py $<TARGET_FILE:assets_oracle>)
set(READER_IMAGE_SOURCES
  ${REPO_ROOT}/lib/Epub/Epub/blocks/ImageBlock.cpp
  ${REPO_ROOT}/lib/Epub/Epub/converters/ImageDecoderFactory.cpp
  ${REPO_ROOT}/test/image_golden/legacy/PngToFramebufferConverter.cpp
  ${REPO_ROOT}/test/image_golden/legacy/JpegToFramebufferConverter.cpp
  ${REPO_ROOT}/test/image_golden/legacy/GifToFramebufferConverter.cpp
  ${REPO_ROOT}/test/image_golden/legacy/ImageToFramebufferDecoder.cpp
  ${REPO_ROOT}/lib/Epub/Epub/converters/ImageDimsProbe.cpp
  ${DECODER_SOURCE_DIR}/JPEGDEC/src/JPEGDEC.cpp)
add_executable(image_block_oracle ImageBlockOracle.cpp ${READER_IMAGE_SOURCES})
get_target_property(ASSET_INCLUDES assets_oracle INCLUDE_DIRECTORIES)
target_include_directories(image_block_oracle PRIVATE ${ASSET_INCLUDES} ${REPO_ROOT}/lib/Epub ${REPO_ROOT}/lib/Epub/Epub)
target_link_libraries(image_block_oracle PRIVATE xp_ffi_host)
add_test(NAME ImageBlockGoldens COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/image_block.py $<TARGET_FILE:image_block_oracle>)
get_target_property(ASSET_SOURCES assets_oracle SOURCES)
list(FILTER ASSET_SOURCES EXCLUDE REGEX "xp_ffi_host.cpp$")
add_executable(asset_allocations ${ASSET_SOURCES} Allocation.cpp)
target_compile_definitions(asset_allocations PRIVATE __LINUX__)
target_include_directories(asset_allocations PRIVATE ${ASSET_INCLUDES} ${REPO_ROOT}/rust/crates/xp-ffi/include)
add_dependencies(asset_allocations xp_ffi_host_build)
target_link_libraries(asset_allocations PRIVATE ${XP_FFI_HOST_ARCHIVE})
add_test(NAME AssetAllocationFailures COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/allocations.py $<TARGET_FILE:asset_allocations>)
add_executable(image_block_allocations ImageBlockOracle.cpp Allocation.cpp ${READER_IMAGE_SOURCES})
target_compile_definitions(image_block_allocations PRIVATE XP_ASSET_ALLOC_CHECK XP_APP_TEST __LINUX__)
target_compile_definitions(image_block_oracle PRIVATE __LINUX__)
target_compile_options(image_block_oracle PRIVATE -UNDEBUG)
target_compile_options(image_block_allocations PRIVATE -UNDEBUG)
target_include_directories(image_block_allocations PRIVATE ${ASSET_INCLUDES} ${REPO_ROOT}/lib/Epub ${REPO_ROOT}/lib/Epub/Epub ${REPO_ROOT}/rust/crates/xp-ffi/include)
add_dependencies(image_block_allocations xp_ffi_host_build)
target_link_libraries(image_block_allocations PRIVATE ${XP_FFI_HOST_ARCHIVE})
if(APPLE)
  # Discard unused firmware entry points from the Rust archive in these probes.
  target_link_options(asset_allocations PRIVATE -Wl,-dead_strip)
  target_link_options(image_block_allocations PRIVATE -Wl,-dead_strip)
endif()
add_test(NAME ImageCacheAllocations COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/contracts.py $<TARGET_FILE:image_block_allocations>)
add_executable(asset_contracts Contracts.cpp Allocation.cpp ${REPO_ROOT}/test/dlg_legacy/QrUtils.cpp ${REPO_ROOT}/test/dlg_legacy/qrcode.c)
target_include_directories(asset_contracts PRIVATE ${ASSET_INCLUDES} ${REPO_ROOT}/rust/crates/xp-ffi/include)
add_dependencies(asset_contracts xp_ffi_host_build)
target_link_libraries(asset_contracts PRIVATE ${XP_FFI_HOST_ARCHIVE})
add_test(NAME AssetBufferContracts COMMAND asset_contracts)
target_compile_options(asset_contracts PRIVATE -UNDEBUG)
set(ASSET_REFERENCE_ROOT "" CACHE PATH "Optional ba6860d8 export for resource measurements")
if(ASSET_REFERENCE_ROOT)
  set(ASSET_REFERENCE_QR_SOURCE_DIR "${ASSET_REFERENCE_ROOT}/.pio/libdeps/default/QRCode/src"
    CACHE PATH "Original QRCode 0.0.1 source for the historical allocation reference")
  add_executable(asset_reference_allocations Oracle.cpp Allocation.cpp
    ${ASSET_REFERENCE_ROOT}/lib/JpegToBmpConverter/JpegToBmpConverter.cpp
    ${ASSET_REFERENCE_ROOT}/src/util/QrUtils.cpp ${ASSET_REFERENCE_ROOT}/src/util/ScreenshotUtil.cpp
    ${REPO_ROOT}/lib/GfxRenderer/BitmapHelpers.cpp ${REPO_ROOT}/lib/Utf8/Utf8.cpp
    ${DECODER_SOURCE_DIR}/JPEGDEC/src/JPEGDEC.cpp ${ASSET_REFERENCE_QR_SOURCE_DIR}/qrcode.c)
  target_compile_definitions(asset_reference_allocations PRIVATE __LINUX__)
  target_include_directories(asset_reference_allocations PRIVATE ${ASSET_INCLUDES} ${REPO_ROOT}/rust/crates/xp-ffi/include)
  target_include_directories(asset_reference_allocations BEFORE PRIVATE ${ASSET_REFERENCE_QR_SOURCE_DIR})
  add_dependencies(asset_reference_allocations xp_ffi_host_build)
  target_link_libraries(asset_reference_allocations PRIVATE ${XP_FFI_HOST_ARCHIVE})
endif()

add_executable(image_asset_failures ImageFailures.cpp Allocation.cpp
  ${REPO_ROOT}/lib/Epub/Epub/blocks/ImageBlock.cpp
  ${REPO_ROOT}/lib/Epub/Epub/converters/ImageDecoderFactory.cpp
  ${REPO_ROOT}/test/image_golden/legacy/PngToFramebufferConverter.cpp
  ${REPO_ROOT}/test/image_golden/legacy/JpegToFramebufferConverter.cpp
  ${REPO_ROOT}/test/image_golden/legacy/GifToFramebufferConverter.cpp
  ${REPO_ROOT}/test/image_golden/legacy/ImageToFramebufferDecoder.cpp
  ${REPO_ROOT}/lib/Epub/Epub/converters/ImageDimsProbe.cpp
  ${DECODER_SOURCE_DIR}/JPEGDEC/src/JPEGDEC.cpp)
target_compile_definitions(image_asset_failures PRIVATE XP_APP_TEST __LINUX__)
target_compile_options(image_asset_failures PRIVATE -UNDEBUG)
target_include_directories(image_asset_failures PRIVATE ${ASSET_INCLUDES}
  ${REPO_ROOT}/lib/Epub ${REPO_ROOT}/lib/Epub/Epub ${REPO_ROOT}/lib/PngDiagnostics
  ${REPO_ROOT}/lib/GifSupport ${REPO_ROOT}/rust/crates/xp-ffi/include)
add_dependencies(image_asset_failures xp_ffi_host_build)
target_link_libraries(image_asset_failures PRIVATE ${XP_FFI_HOST_ARCHIVE})
add_test(NAME ImageAssetFailurePaths COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/image_failures.py $<TARGET_FILE:image_asset_failures>)

add_executable(qr_bitmap qr/Bitmap.cpp ${REPO_ROOT}/test/dlg_legacy/QrUtils.cpp
  ${REPO_ROOT}/test/dlg_legacy/qrcode.c)
target_include_directories(qr_bitmap PRIVATE ${ASSET_INCLUDES})
target_compile_options(qr_bitmap PRIVATE -UNDEBUG)
target_link_libraries(qr_bitmap PRIVATE xp_ffi_host)
add_dependencies(assets_oracle qr_bitmap)
add_test(NAME QrModuleGoldens COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/qr/check.py $<TARGET_FILE:qr_bitmap>)

get_target_property(READER_HOST_INCLUDES xp_ffi_host INTERFACE_INCLUDE_DIRECTORIES)
target_include_directories(image_block_allocations PRIVATE ${READER_HOST_INCLUDES})
target_include_directories(image_asset_failures PRIVATE ${READER_HOST_INCLUDES})

add_executable(serial_screenshot_race SerialScreenshot.cpp)
target_include_directories(serial_screenshot_race PRIVATE ${REPO_ROOT}/rust/crates/xp-ffi/include ${REPO_ROOT}/src/util ${REPO_ROOT}/lib/GfxRenderer)
target_compile_options(serial_screenshot_race PRIVATE -UNDEBUG)
find_package(Threads REQUIRED)
target_link_libraries(serial_screenshot_race PRIVATE Threads::Threads)
add_test(NAME SerialScreenshotRace COMMAND serial_screenshot_race)
set_tests_properties(SerialScreenshotRace PROPERTIES TIMEOUT 10)
