cmake_minimum_required(VERSION 3.20)
if(CMAKE_SOURCE_DIR STREQUAL CMAKE_CURRENT_SOURCE_DIR)
  project(reader_render_resources NONE)
  enable_testing()
endif()
find_program(RENDER_RESOURCES_CARGO cargo REQUIRED)
foreach(mode IN ITEMS default strips)
  set(features)
  set(name ReaderRenderResources)
  if(mode STREQUAL strips)
    set(features --features reader-strips)
    set(name ReaderRenderResourcesStrips)
  endif()
  include(${CMAKE_CURRENT_SOURCE_DIR}/../cmake/rust_test.cmake)
xp_rust_test(${name} ${CMAKE_CURRENT_SOURCE_DIR}/Cargo.toml
  CARGO ${RENDER_RESOURCES_CARGO} ARGS --locked --offline --lib ${features})
endforeach()

if(TARGET ReaderPageTransfer)
  find_package(Python3 REQUIRED COMPONENTS Interpreter)
  add_test(NAME ReaderResourceAccess COMMAND ${Python3_EXECUTABLE}
    ${CMAKE_CURRENT_SOURCE_DIR}/test_resource_access.py)
  set(PHYSICAL_DIR ${CMAKE_CURRENT_BINARY_DIR}/composition)
  execute_process(COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/extract_physical.py
    ${PHYSICAL_DIR} COMMAND_ERROR_IS_FATAL ANY)
  set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS
    extract_physical.py PendingSource.cpp.in ${REPO_ROOT}/lib/hal/HalDisplay.cpp ResourceCallbacks.h PhysicalFrame.cpp.in LogParity.cpp.in PixelPhysical.cpp.in Frequency.cpp.in SessionFrame.cpp.in
    parent_frame.inc
    ${REPO_ROOT}/test/reader_page_owner/extract_frame.py
    ${REPO_ROOT}/test/reader_page_owner/Frame.cpp.in
    ${REPO_ROOT}/test/reader_page_owner/frame_renderer.inc
    ${REPO_ROOT}/test/reader_page_owner/PageTransfer.cpp
    ${REPO_ROOT}/test/reader_lifecycle/test_popup_resource.py
    ${REPO_ROOT}/test/section_golden/stubs/GfxRenderer.h
    ${REPO_ROOT}/test/page_golden/ReaderStripReplay.cpp
    ${REPO_ROOT}/src/CrossPointSettings.cpp
    ${REPO_ROOT}/src/activities/reader/RustEpubResources.cpp)
  add_executable(ReaderPendingSource ${PHYSICAL_DIR}/PendingSource.cpp)
  target_compile_options(ReaderPendingSource PRIVATE -UNDEBUG)
  add_test(NAME ReaderPendingSource COMMAND ReaderPendingSource)
  get_target_property(RESOURCE_SOURCES ReaderPageTransfer SOURCES)
  get_target_property(RESOURCE_INCLUDES ReaderPageTransfer INCLUDE_DIRECTORIES)
  list(FILTER RESOURCE_SOURCES EXCLUDE REGEX "PageFrame.cpp$")
  set(COMPOSITION_SOURCES)
  foreach(source IN LISTS RESOURCE_SOURCES)
    if(IS_ABSOLUTE "${source}")
      list(APPEND COMPOSITION_SOURCES "${source}")
    else()
      list(APPEND COMPOSITION_SOURCES "${REPO_ROOT}/test/reader_page_owner/${source}")
    endif()
  endforeach()
  foreach(mode IN ITEMS default strips)
    if(mode STREQUAL strips AND NOT XP_FFI_HOST_FEATURES MATCHES "(^|,)reader-strips(,|$)")
      continue()
    endif()
    set(features ${XP_FFI_HOST_FEATURES})
    set(definitions XP_EPUB_PAGE_OWNER_TEST=1)
    if(mode STREQUAL strips)
      list(APPEND definitions XP_STRIP_RENDER=1)
    else()
      string(REPLACE ",reader-strips" "" features "${features}")
    endif()
    if(mode STREQUAL default AND features STREQUAL XP_FFI_HOST_FEATURES
       AND XP_FFI_HOST_WORKSPACE STREQUAL "${REPO_ROOT}/rust" AND RENDER_RESOURCES_CARGO STREQUAL XP_FFI_CARGO
       AND (NOT XP_FFI_HOST_CARGO_ARGS OR XP_FFI_HOST_CARGO_ARGS STREQUAL "--offline"))
      set(archive ${XP_FFI_HOST_ARCHIVE})
      add_custom_target(ResourceArchive_${mode} DEPENDS xp_ffi_host_build)
    else()
      set(archive ${CMAKE_CURRENT_BINARY_DIR}/full-${mode}/${XP_FFI_HOST_TRIPLE}/release/libxp_ffi.a)
      # Cargo tracks the Rust workspace, transitive crates and build-script inputs.
      add_custom_target(ResourceArchive_${mode}
        COMMAND ${RENDER_RESOURCES_CARGO} build --release --offline --locked
          --manifest-path ${REPO_ROOT}/rust/Cargo.toml -p xp-ffi --target ${XP_FFI_HOST_TRIPLE}
          --target-dir ${CMAKE_CURRENT_BINARY_DIR}/full-${mode} --features ${features}
        BYPRODUCTS ${archive}
        VERBATIM)
    endif()
    if(mode STREQUAL default AND XP_FFI_HOST_FEATURES MATCHES "(^|,)(display-panel|display-uc8253)(,|$)")
      foreach(fixture IN ITEMS ResidentPreparation DenseReplay)
        add_executable(Reader${fixture} ${fixture}.cpp ${REPO_ROOT}/test/cmake/xp_ffi_host.cpp)
        add_dependencies(Reader${fixture} ResourceArchive_${mode})
        target_include_directories(Reader${fixture} PRIVATE
          ${REPO_ROOT}/rust/crates/xp-ffi/include ${REPO_ROOT}/test/reader_lifecycle)
        target_compile_options(Reader${fixture} PRIVATE -UNDEBUG)
        target_link_libraries(Reader${fixture} PRIVATE ${archive})
        add_test(NAME Reader${fixture} COMMAND Reader${fixture})
      endforeach()
      target_compile_definitions(ReaderResidentPreparation PRIVATE XP_FFI_HOST_FAULT_INJECTION)
      add_test(NAME ReaderFullImage COMMAND ReaderResidentPreparation --full-image)
      add_test(NAME ReaderSequencedStatusImage COMMAND ReaderResidentPreparation --sequenced-image)
      add_test(NAME ReaderResidentImage COMMAND ReaderResidentPreparation --image)
      add_test(NAME ReaderDenseFooter COMMAND ReaderDenseReplay --footer-overlap)
      add_test(NAME ReaderStyledText COMMAND ReaderDenseReplay --styles-admitted)
    endif()
    if(mode STREQUAL strips)
      add_executable(ReaderResourceComposition_${mode} ${COMPOSITION_SOURCES} ${PHYSICAL_DIR}/ResourceFrame.cpp
        ${REPO_ROOT}/test/cmake/xp_ffi_host.cpp)
      add_dependencies(ReaderResourceComposition_${mode} ResourceArchive_${mode} ReaderPageTransfer)
      target_include_directories(ReaderResourceComposition_${mode} PRIVATE
        ${REPO_ROOT}/test/reader_lifecycle/native_render ${PHYSICAL_DIR}/physical ${RESOURCE_INCLUDES} ${CMAKE_CURRENT_SOURCE_DIR} ${REPO_ROOT} ${REPO_ROOT}/lib
        ${REPO_ROOT}/rust/crates/xp-ffi/include)
      target_compile_definitions(ReaderResourceComposition_${mode} PRIVATE ${definitions})
      target_compile_options(ReaderResourceComposition_${mode} PRIVATE -UNDEBUG -include ${REPO_ROOT}/test/reader_lifecycle/legacy_render_wire.h)
      target_link_libraries(ReaderResourceComposition_${mode} PRIVATE ${archive})
      add_test(NAME ReaderResourceComposition_${mode} COMMAND ${Python3_EXECUTABLE}
        ${REPO_ROOT}/test/page_codec_diff/run.py --dump $<TARGET_FILE:ReaderResourceComposition_${mode}>)
    endif()
    set(SESSION_SOURCES ${COMPOSITION_SOURCES})
    list(FILTER SESSION_SOURCES EXCLUDE REGEX "PageTransfer.cpp$")
    add_executable(ReaderSessionComposition_${mode} ${SESSION_SOURCES}
      ${PHYSICAL_DIR}/SessionTransfer.cpp ${PHYSICAL_DIR}/SessionFrame.cpp
      ${REPO_ROOT}/test/cmake/xp_ffi_host.cpp)
    add_dependencies(ReaderSessionComposition_${mode} ResourceArchive_${mode} ReaderPageTransfer)
    target_include_directories(ReaderSessionComposition_${mode} PRIVATE
      ${REPO_ROOT}/test/reader_lifecycle/native_render ${PHYSICAL_DIR}/physical ${RESOURCE_INCLUDES}
      ${REPO_ROOT}/test ${REPO_ROOT}/test/reader_page_owner ${REPO_ROOT} ${REPO_ROOT}/lib
      ${REPO_ROOT}/rust/crates/xp-ffi/include)
    target_compile_definitions(ReaderSessionComposition_${mode} PRIVATE ${definitions})
    target_compile_options(ReaderSessionComposition_${mode} PRIVATE -UNDEBUG
      -include ${REPO_ROOT}/test/reader_lifecycle/legacy_render_wire.h)
    target_link_libraries(ReaderSessionComposition_${mode} PRIVATE ${archive})
    add_test(NAME ReaderSessionComposition_${mode} COMMAND ${Python3_EXECUTABLE}
      ${REPO_ROOT}/test/page_codec_diff/run.py --dump $<TARGET_FILE:ReaderSessionComposition_${mode}>)
    add_executable(ReaderResourceLogParity_${mode} ${PHYSICAL_DIR}/LogParity.cpp
      ${REPO_ROOT}/test/cmake/xp_ffi_host.cpp)
    add_dependencies(ReaderResourceLogParity_${mode} ResourceArchive_${mode})
    target_include_directories(ReaderResourceLogParity_${mode} PRIVATE
      ${PHYSICAL_DIR} ${REPO_ROOT}/src ${REPO_ROOT}/rust/crates/xp-ffi/include)
    target_compile_definitions(ReaderResourceLogParity_${mode} PRIVATE ${definitions})
    target_compile_options(ReaderResourceLogParity_${mode} PRIVATE -UNDEBUG -include ${REPO_ROOT}/test/reader_lifecycle/legacy_render_wire.h)
    target_link_libraries(ReaderResourceLogParity_${mode} PRIVATE ${archive})
    add_test(NAME ReaderResourceLogParity_${mode} COMMAND ReaderResourceLogParity_${mode})
    add_executable(ReaderRefreshFrequency_${mode} ${PHYSICAL_DIR}/Frequency.cpp ${REPO_ROOT}/test/cmake/xp_ffi_host.cpp)
    add_dependencies(ReaderRefreshFrequency_${mode} ResourceArchive_${mode})
    target_include_directories(ReaderRefreshFrequency_${mode} PRIVATE ${REPO_ROOT}/test ${REPO_ROOT}/rust/crates/xp-ffi/include)
    target_compile_options(ReaderRefreshFrequency_${mode} PRIVATE -UNDEBUG)
    target_link_libraries(ReaderRefreshFrequency_${mode} PRIVATE ${archive})
    add_test(NAME ReaderRefreshFrequency_${mode} COMMAND ReaderRefreshFrequency_${mode})
  endforeach()
  function(add_resource_pixel_composition)
    if(NOT TARGET ReaderStripReplay)
      return()
    endif()
    find_package(Python3 REQUIRED COMPONENTS Interpreter)
    set(source ${REPO_ROOT}/test/reader_render_resources)
    set(binary ${CMAKE_BINARY_DIR}/reader_render_resources)
    get_target_property(sources ReaderStripReplay SOURCES)
    list(REMOVE_ITEM sources ReaderStripReplay.cpp)
    set(absolute_sources)
    foreach(path IN LISTS sources)
      if(IS_ABSOLUTE "${path}")
        list(APPEND absolute_sources "${path}")
      else()
        list(APPEND absolute_sources "${REPO_ROOT}/test/page_golden/${path}")
      endif()
    endforeach()
    get_target_property(includes ReaderStripReplay INCLUDE_DIRECTORIES)
    get_target_property(definitions ReaderStripReplay COMPILE_DEFINITIONS)
    add_executable(ReaderRustStripReplay ${absolute_sources}
      ${binary}/composition/RustStripReplay.cpp ${binary}/composition/PixelPhysical.cpp
      ${REPO_ROOT}/test/cmake/xp_ffi_host.cpp)
    add_dependencies(ReaderRustStripReplay ResourceArchive_strips ReaderStripReplay)
    target_include_directories(ReaderRustStripReplay PRIVATE ${source} ${binary}/composition
      ${REPO_ROOT}/test/page_golden ${includes} ${REPO_ROOT}/rust/crates/xp-ffi/include)
    target_compile_definitions(ReaderRustStripReplay PRIVATE ${definitions})
    target_compile_options(ReaderRustStripReplay PRIVATE -include ${REPO_ROOT}/test/reader_lifecycle/legacy_render_wire.h -UNDEBUG -ffunction-sections -fdata-sections -fno-exceptions)
    if(APPLE)
      target_link_options(ReaderRustStripReplay PRIVATE -Wl,-dead_strip)
    else()
      target_link_options(ReaderRustStripReplay PRIVATE -Wl,--gc-sections)
    endif()
    target_link_libraries(ReaderRustStripReplay PRIVATE ${binary}/full-strips/${XP_FFI_HOST_TRIPLE}/release/libxp_ffi.a)
  endfunction()
  if(STRIP_PLAN AND XP_FFI_HOST_FEATURES MATCHES "(^|,)reader-strips(,|$)")
    add_test(NAME ReaderRustStripReplay COMMAND ${Python3_EXECUTABLE}
      ${REPO_ROOT}/test/page_golden/strip_replay.py $<TARGET_FILE:ReaderRustStripReplay>)
  endif()
  cmake_language(DEFER DIRECTORY ${CMAKE_SOURCE_DIR} CALL add_resource_pixel_composition)
endif()
