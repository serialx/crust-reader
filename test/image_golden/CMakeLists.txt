cmake_minimum_required(VERSION 3.16)
project(image_golden C CXX)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_BUILD_TYPE Release)
get_filename_component(REPO_ROOT "../.." ABSOLUTE)
set(DECODER_SOURCE_DIR "" CACHE PATH "Existing patched PlatformIO libdeps directory")
foreach(lib JPEGDEC)
  if(NOT EXISTS "${DECODER_SOURCE_DIR}/${lib}/src/${lib}.cpp")
    message(FATAL_ERROR "Set DECODER_SOURCE_DIR to patched firmware libdeps")
  endif()
endforeach()
add_executable(image_oracle Oracle.cpp
  ${REPO_ROOT}/test/image_golden/legacy/PngToFramebufferConverter.cpp
  ${REPO_ROOT}/test/image_golden/legacy/JpegToFramebufferConverter.cpp
  ${REPO_ROOT}/test/image_golden/legacy/GifToFramebufferConverter.cpp
  ${REPO_ROOT}/test/image_golden/legacy/ImageToFramebufferDecoder.cpp
  ${REPO_ROOT}/lib/Epub/Epub/converters/ImageDimsProbe.cpp
  ${DECODER_SOURCE_DIR}/JPEGDEC/src/JPEGDEC.cpp
)
target_compile_definitions(image_oracle PRIVATE __LINUX__)
target_include_directories(image_oracle PRIVATE stubs
  ${REPO_ROOT}/test/chapter_html_slim_parser/stubs
  ${REPO_ROOT}/lib/Epub/Epub/converters ${REPO_ROOT}/lib/GfxRenderer
  ${REPO_ROOT}/lib/PngDiagnostics ${REPO_ROOT}/lib/Memory ${REPO_ROOT}/lib/GifSupport
  ${DECODER_SOURCE_DIR}/JPEGDEC/src)
option(IMAGE_ASAN "Instrument host oracle" OFF)
if(IMAGE_ASAN)
  target_compile_options(image_oracle PRIVATE -fsanitize=address,undefined -fno-omit-frame-pointer)
  target_link_options(image_oracle PRIVATE -fsanitize=address,undefined)
endif()

include(${REPO_ROOT}/test/cmake/xp_ffi_host.cmake)
include(${REPO_ROOT}/test/gif_support/oracle.cmake)
target_link_libraries(image_oracle PRIVATE xp_ffi_host)
add_executable(image_failures FailureTest.cpp)
target_link_libraries(image_failures PRIVATE xp_ffi_host)
target_compile_definitions(image_failures PRIVATE XP_FFI_HOST_FAULT_INJECTION)
enable_testing()
add_test(NAME ImagePipelineFailures COMMAND image_failures)
find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_test(NAME ImagePipelineGoldens COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run.py $<TARGET_FILE:image_oracle>)

add_test(NAME ImagePipelineCaseKeys COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_run.py)

add_executable(png_bmp_oracle PngBmpOracle.cpp
  ${REPO_ROOT}/lib/PngToBmpConverter/PngToBmpConverter.cpp
  ${REPO_ROOT}/lib/PngDiagnostics ${REPO_ROOT}/lib/Memory/BuildScratch.cpp)
target_compile_definitions(png_bmp_oracle PRIVATE FREEINK_DEVICE_X3=1)
target_include_directories(png_bmp_oracle PRIVATE stubs ${REPO_ROOT}/test/build_scratch/stubs
  ${REPO_ROOT}/test/chapter_html_slim_parser/stubs
  ${REPO_ROOT}/lib/PngToBmpConverter ${REPO_ROOT}/lib/GfxRenderer
  ${REPO_ROOT}/lib/miniz/src ${REPO_ROOT}/lib/PngDiagnostics ${REPO_ROOT}/lib/Memory)
target_link_libraries(png_bmp_oracle PRIVATE xp_ffi_host)

get_target_property(PNG_BENCH_SOURCES image_oracle SOURCES)
list(REMOVE_ITEM PNG_BENCH_SOURCES Oracle.cpp)
add_executable(png_benchmark PngBenchmark.cpp ${PNG_BENCH_SOURCES})
get_target_property(PNG_BENCH_INCLUDES image_oracle INCLUDE_DIRECTORIES)
target_include_directories(png_benchmark PRIVATE ${PNG_BENCH_INCLUDES})
target_compile_definitions(png_benchmark PRIVATE __LINUX__)
target_link_libraries(png_benchmark PRIVATE xp_ffi_host)

# Optional pinned da609bbf export, kept outside the repository.
set(PNGDEC_REFERENCE_DIR "" CACHE PATH "PNGdec plus lib/ export captured before the Rust replacement")
if(PNGDEC_REFERENCE_DIR)
  set(PNG_REF "${PNGDEC_REFERENCE_DIR}")
  file(GLOB PNG_REF_C "${PNG_REF}/PNGdec/src/*.c")
  set(PNG_REF_SOURCES ${PNG_REF_C}
    ${PNG_REF}/lib/Epub/Epub/converters/PngToFramebufferConverter.cpp
    ${PNG_REF}/PNGdec/src/PNGdec.cpp ${PNG_REF}/lib/PngZlib/PngZlib.cpp
    ${PNG_REF}/lib/miniz/src/miniz_impl.c ${PNG_REF}/lib/miniz/src/MinizCompat.cpp)
  get_target_property(PNG_REFERENCE_SOURCES image_oracle SOURCES)
  list(REMOVE_ITEM PNG_REFERENCE_SOURCES
    ${REPO_ROOT}/test/image_golden/legacy/PngToFramebufferConverter.cpp)
  add_executable(image_oracle_reference ${PNG_REFERENCE_SOURCES} ${PNG_REF_SOURCES})
  target_include_directories(image_oracle_reference PRIVATE ${PNG_BENCH_INCLUDES}
    ${PNG_REF}/PNGdec/src ${PNG_REF}/lib/PngZlib ${PNG_REF}/lib/miniz/src)
  target_compile_definitions(image_oracle_reference PRIVATE __LINUX__ MAX_WIDTH=3072 PNG_MAX_BUFFERED_PIXELS=16416)
  target_link_libraries(image_oracle_reference PRIVATE xp_ffi_host)
endif()

add_test(NAME PngConsumerGoldens COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/png_run.py ${CMAKE_CURRENT_BINARY_DIR})
add_test(NAME PngSleepLoan COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/png_run.py --sleep-loan ${CMAKE_CURRENT_BINARY_DIR}/sleep-loan)

add_executable(png_resources PngResources.cpp)
add_dependencies(png_resources xp_ffi_host_build)
target_include_directories(png_resources PRIVATE ${REPO_ROOT}/rust/crates/xp-ffi/include)
target_link_libraries(png_resources PRIVATE ${XP_FFI_HOST_ARCHIVE})

add_executable(png_header_test PngHeaderTest.cpp)
target_link_libraries(png_header_test PRIVATE xp_ffi_host)
add_test(NAME PngSleepHeader COMMAND png_header_test)
add_test(NAME PngResources COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/png_resources.py $<TARGET_FILE:png_resources> $<TARGET_FILE:png_bmp_oracle>)

include(${CMAKE_CURRENT_SOURCE_DIR}/diagnostics.cmake)

add_executable(gif_resources PngResources.cpp)
add_dependencies(gif_resources xp_ffi_host_build)
target_compile_definitions(gif_resources PRIVATE RESOURCE_GIF)
target_include_directories(gif_resources PRIVATE ${REPO_ROOT}/rust/crates/xp-ffi/include)
target_link_libraries(gif_resources PRIVATE ${XP_FFI_HOST_ARCHIVE})

add_test(NAME ImageDiagnosticGoldens COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/diagnostics.py ${CMAKE_CURRENT_BINARY_DIR}
  --goldens ${CMAKE_CURRENT_SOURCE_DIR}/diagnostic-goldens.json.gz
  --exceptions ${CMAKE_CURRENT_SOURCE_DIR}/diagnostic-exceptions.json
  --report ${CMAKE_CURRENT_BINARY_DIR}/diagnostic-results.json)

add_executable(gif_read_probe GifReadProbe.cpp)
target_link_libraries(gif_read_probe PRIVATE xp_ffi_host)
add_test(NAME GifDiagnosticBounds COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/gif_diagnostic_bounds.py ${CMAKE_CURRENT_BINARY_DIR})
add_test(NAME ImageAllocationDiagnostics COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/allocation_diagnostics.py ${CMAKE_CURRENT_BINARY_DIR})

add_executable(pipeline_diagnostic_probe PipelineDiagnosticProbe.cpp)
target_include_directories(pipeline_diagnostic_probe PRIVATE stubs
  ${REPO_ROOT}/test/chapter_html_slim_parser/stubs ${REPO_ROOT}/lib/Epub/Epub/converters)
target_compile_definitions(pipeline_diagnostic_probe PRIVATE XP_FFI_HOST_FAULT_INJECTION)
target_link_libraries(pipeline_diagnostic_probe PRIVATE xp_ffi_host)
add_test(NAME ImageCacheDiagnostics COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/cache_diagnostics.py $<TARGET_FILE:pipeline_diagnostic_probe>)
add_executable(gif_pipeline_diagnostic_probe GifPipelineDiagnosticProbe.cpp)
target_include_directories(gif_pipeline_diagnostic_probe PRIVATE stubs
  ${REPO_ROOT}/test/chapter_html_slim_parser/stubs ${REPO_ROOT}/lib/GifSupport)
target_link_libraries(gif_pipeline_diagnostic_probe PRIVATE xp_ffi_host)
add_test(NAME GifPipelineDiagnostics COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/gif_pipeline_diagnostics.py $<TARGET_FILE:gif_pipeline_diagnostic_probe>
  ${REPO_ROOT}/test/gif_support/oracle.py
  --frame-oracle $<TARGET_FILE:image_oracle>
  --exceptions ${CMAKE_CURRENT_SOURCE_DIR}/pipeline-mutation-exceptions.json)
add_test(NAME ImagePipelineDiagnostics COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/pipeline_diagnostics.py $<TARGET_FILE:image_oracle>
  --corpus ${CMAKE_CURRENT_SOURCE_DIR}/corpus.tar.gz
  --goldens ${CMAKE_CURRENT_SOURCE_DIR}/pipeline-diagnostic-goldens.json.gz
  --report ${CMAKE_CURRENT_BINARY_DIR}/pipeline-diagnostic-results.json)

# The same frozen variant-2 records also exercise the shipping Rust reader binding.
add_custom_command(OUTPUT ${CMAKE_CURRENT_BINARY_DIR}/ReaderImageLeaves.cpp
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/reader_leaves.py
    ${REPO_ROOT}/lib/Epub/Epub/blocks/ImageBlock.cpp ${CMAKE_CURRENT_BINARY_DIR}/ReaderImageLeaves.cpp
  DEPENDS reader_leaves.py ${REPO_ROOT}/lib/Epub/Epub/blocks/ImageBlock.cpp VERBATIM)
get_target_property(READER_IMAGE_SOURCES image_oracle SOURCES)
add_executable(image_reader_oracle ${READER_IMAGE_SOURCES}
  ${CMAKE_CURRENT_BINARY_DIR}/ReaderImageLeaves.cpp
  ${REPO_ROOT}/test/image_golden/legacy/ImageDecoderFactory.cpp)
target_include_directories(image_reader_oracle PRIVATE ${PNG_BENCH_INCLUDES})
target_compile_definitions(image_reader_oracle PRIVATE __LINUX__ READER_IMAGE_ORACLE XP_FFI_HOST_FAULT_INJECTION)
target_link_libraries(image_reader_oracle PRIVATE xp_ffi_host)
add_test(NAME ReaderImageGoldens COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/reader_run.py $<TARGET_FILE:image_reader_oracle>)
add_test(NAME ReaderImageFailures COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/reader_failures.py $<TARGET_FILE:image_reader_oracle>)

add_test(NAME ReaderImageProbeFailures COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/reader_probe_failures.py $<TARGET_FILE:image_reader_oracle>)

set(JPEG_DIAGNOSTIC_DECODER ${DECODER_SOURCE_DIR}/JPEGDEC/src/JPEGDEC.cpp)
include(${CMAKE_CURRENT_SOURCE_DIR}/jpeg_diagnostic.cmake)

add_test(NAME ReaderImageProbeCorpus COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/reader_probe_corpus.py $<TARGET_FILE:image_reader_oracle>)

# Same target and patched JPEGDEC on both sides of the cover adapter migration.
add_executable(picture_old ${READER_IMAGE_SOURCES})
add_executable(picture_new Oracle.cpp ${CMAKE_CURRENT_BINARY_DIR}/ReaderImageLeaves.cpp
  ${REPO_ROOT}/lib/Epub/Epub/converters/ImageDimsProbe.cpp
  ${REPO_ROOT}/lib/Epub/Epub/converters/JpegToFramebufferConverter.cpp
  ${REPO_ROOT}/lib/Epub/Epub/converters/PngToFramebufferConverter.cpp
  ${REPO_ROOT}/lib/Epub/Epub/converters/ImageDecoderFactory.cpp
  ${DECODER_SOURCE_DIR}/JPEGDEC/src/JPEGDEC.cpp)
foreach(target picture_old picture_new)
  target_include_directories(${target} PRIVATE ${PNG_BENCH_INCLUDES})
  target_compile_definitions(${target} PRIVATE __LINUX__ PICTURE_TIMING)
  target_link_libraries(${target} PRIVATE xp_ffi_host)
endforeach()
add_test(NAME PictureComparison COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/pictures.py
  $<TARGET_FILE:picture_old> $<TARGET_FILE:picture_new>)

add_executable(picture_hints hints.cpp)
target_link_libraries(picture_hints PRIVATE xp_ffi_host)
add_test(NAME PictureHints COMMAND picture_hints)

# Compare the port with the reader under exactly the faults used above
# against the frozen converters. Keep their accounting reports separate.
get_target_property(PICTURE_SOURCES picture_new SOURCES)
add_executable(picture_faults ${PICTURE_SOURCES})
set_target_properties(picture_faults PROPERTIES RUNTIME_OUTPUT_DIRECTORY ${CMAKE_CURRENT_BINARY_DIR}/picture)
target_include_directories(picture_faults PRIVATE ${PNG_BENCH_INCLUDES})
target_compile_definitions(picture_faults PRIVATE __LINUX__ READER_IMAGE_ORACLE XP_FFI_HOST_FAULT_INJECTION)
target_link_libraries(picture_faults PRIVATE xp_ffi_host)
add_test(NAME PictureFailures COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/reader_failures.py $<TARGET_FILE:picture_faults>)
add_test(NAME PictureProbeFailures COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/reader_probe_failures.py $<TARGET_FILE:picture_faults>)

target_compile_definitions(picture_new PRIVATE PICTURE_SELECTOR)
target_compile_definitions(picture_faults PRIVATE PICTURE_SELECTOR)

# Exercise the immediate parent factory and adapters with the same JPEGDEC
# callback as picture_new. PictureComparison retains the older independent codecs.
set(FACTORY_SOURCES ${PICTURE_SOURCES})
list(FILTER FACTORY_SOURCES EXCLUDE REGEX "/(ImageDecoderFactory|PngToFramebufferConverter).cpp$")
add_executable(picture_factory ${FACTORY_SOURCES} legacy/ImageDecoderFactory.cpp
  legacy/adapter/FramebufferAdapters.cpp legacy/adapter/GifToFramebufferConverter.cpp)
target_include_directories(picture_factory PRIVATE legacy/adapter legacy ${PNG_BENCH_INCLUDES})
target_compile_definitions(picture_factory PRIVATE __LINUX__ PICTURE_TIMING PICTURE_FACTORY)
target_link_libraries(picture_factory PRIVATE xp_ffi_host)
add_test(NAME PictureFactoryComparison COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/pictures.py
  $<TARGET_FILE:picture_factory> $<TARGET_FILE:picture_new>)
add_test(NAME PictureSelectorProbes COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/reader_probe_corpus.py $<TARGET_FILE:picture_faults>)
add_test(NAME PictureLegacySelection COMMAND image_reader_oracle)
add_test(NAME PictureSelection COMMAND picture_faults)
