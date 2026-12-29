cmake_minimum_required(VERSION 3.16)
if(CMAKE_SOURCE_DIR STREQUAL CMAKE_CURRENT_SOURCE_DIR)
  project(text_golden C CXX)
  set(CMAKE_CXX_STANDARD 20)
  set(CMAKE_CXX_STANDARD_REQUIRED ON)
  get_filename_component(REPO_ROOT "../.." ABSOLUTE)
  include(../cmake/xp_ffi_host.cmake)
  enable_testing()
endif()
find_package(Python3 REQUIRED COMPONENTS Interpreter)
set(FONT_SDK ${REPO_ROOT}/freeink-sdk/libs/font/FreeInkFont)
file(GLOB FT_SOURCES ${FONT_SDK}/src/freetype/*.c)
include(../theme_oracle/inputs.cmake)
set(INSTRUMENTED ${CMAKE_CURRENT_BINARY_DIR}/instrumented)
# Components include the core by relative path, so keep the SDK header tree together.
set(UI_HEADERS ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/include)
set(OBSERVED_UI ${INSTRUMENTED}/freeink-ui)
file(GLOB_RECURSE ui_headers CONFIGURE_DEPENDS RELATIVE ${UI_HEADERS} ${UI_HEADERS}/*.h)
list(REMOVE_ITEM ui_headers FreeInkUICore.h)
foreach(header IN LISTS ui_headers)
  configure_file(${UI_HEADERS}/${header} ${OBSERVED_UI}/${header} COPYONLY)
endforeach()
add_custom_command(OUTPUT ${INSTRUMENTED}/ParentHeader.h ${INSTRUMENTED}/ParentHeader.cpp
  ${OBSERVED_UI}/FreeInkUICore.h ${INSTRUMENTED}/PreparedHeader.cpp ${INSTRUMENTED}/EpdFont.cpp ${INSTRUMENTED}/PreparedScreenText.cpp ${INSTRUMENTED}/GfxRenderer.cpp ${INSTRUMENTED}/GfxRenderer.h ${INSTRUMENTED}/RustUiRenderer.cpp
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/instrument.py ${REPO_ROOT} ${INSTRUMENTED}
  DEPENDS instrument.py ${UI_HEADERS}/FreeInkUICore.h ${THEME_ORACLE_INPUTS} ${REPO_ROOT}/lib/EpdFont/EpdFont.cpp ${REPO_ROOT}/lib/GfxRenderer/PreparedScreenText.cpp ${REPO_ROOT}/lib/GfxRenderer/RustUiRenderer.cpp ${REPO_ROOT}/lib/GfxRenderer/GfxRenderer.cpp ${REPO_ROOT}/lib/GfxRenderer/GfxRenderer.h
  VERBATIM)
include(../cmake/golden_fonts.cmake)
add_executable(TextGolden TextGolden.cpp ${INSTRUMENTED}/GfxRenderer.cpp

  ${INSTRUMENTED}/EpdFont.cpp ${REPO_ROOT}/lib/EpdFont/EpdFontFamily.cpp
  ${REPO_ROOT}/test/sdfont_legacy/SdCardFont.cpp ${REPO_ROOT}/test/font_cache/legacy/FontDecompressor.cpp
  ${REPO_ROOT}/test/vector_font/legacy/TtfEpdFont.cpp
  ${REPO_ROOT}/lib/MiniBidi/RustBidi.cpp
  ${REPO_ROOT}/lib/Utf8/Utf8.cpp ${REPO_ROOT}/lib/InflateReader/InflateReader.cpp
  ${REPO_ROOT}/lib/Memory/BuildScratch.cpp
  ${FONT_SDK}/src/FtFont.cpp ${FONT_SDK}/src/FontAlloc.c ${FONT_SDK}/src/Gsub.cpp ${FONT_SDK}/src/Gpos.cpp
  ${FT_SOURCES})
use_golden_fonts(TextGolden TextGolden.cpp)
target_include_directories(TextGolden PRIVATE ${INSTRUMENTED} stubs .
  ${REPO_ROOT}/src ${REPO_ROOT}/lib/Branding ${REPO_ROOT}/lib/GfxRenderer ${REPO_ROOT}/test/sdfont_legacy ${REPO_ROOT}/lib/EpdFont
  ${REPO_ROOT}/lib/MiniBidi ${REPO_ROOT}/lib/Memory ${REPO_ROOT}/lib/Utf8
  ${REPO_ROOT}/lib/InflateReader
  ${FONT_SDK}/include ${FONT_SDK}/third_party/freetype/include ${FONT_SDK}/third_party/stb)
target_compile_definitions(TextGolden PRIVATE BOARD_HAS_PSRAM=1
  FREEINK_FONT_ENABLE_AUTOHINT=1)
target_compile_options(TextGolden PRIVATE -ffunction-sections -fdata-sections -fno-exceptions)
if(APPLE)
  target_link_options(TextGolden PRIVATE -Wl,-dead_strip)
else()
  target_link_options(TextGolden PRIVATE -Wl,--gc-sections)
endif()
target_link_libraries(TextGolden PRIVATE xp_ffi_host)
add_test(NAME TextGolden COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run.py check
  --binary $<TARGET_FILE:TextGolden> --work-dir ${CMAKE_CURRENT_BINARY_DIR}/check)
add_test(NAME TextDrawGolden COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/draw_run.py check
  --binary $<TARGET_FILE:TextGolden> --work-dir ${CMAKE_CURRENT_BINARY_DIR}/draw-check)

# Exercise the real font/resource bridge with full-frame and 16-row targets.
get_target_property(TEXT_GOLDEN_SOURCES TextGolden SOURCES)
list(REMOVE_ITEM TEXT_GOLDEN_SOURCES TextGolden.cpp)
add_executable(UiSceneTarget UiSceneTarget.cpp ../boot_ui/CrashBands.cpp ${TEXT_GOLDEN_SOURCES}
  ${INSTRUMENTED}/RustUiRenderer.cpp
  ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp)
target_include_directories(UiSceneTarget PRIVATE $<TARGET_PROPERTY:TextGolden,INCLUDE_DIRECTORIES>
  ${OBSERVED_UI})
target_compile_definitions(UiSceneTarget PRIVATE $<TARGET_PROPERTY:TextGolden,COMPILE_DEFINITIONS>)
target_compile_options(UiSceneTarget PRIVATE $<TARGET_PROPERTY:TextGolden,COMPILE_OPTIONS> -UNDEBUG)
target_link_options(UiSceneTarget PRIVATE $<TARGET_PROPERTY:TextGolden,LINK_OPTIONS>)
target_link_libraries(UiSceneTarget PRIVATE simple_compare_host ScreenBandChrome)
add_test(NAME UiSceneTarget COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/ui_scene_target.py $<TARGET_FILE:UiSceneTarget>)

add_executable(BootSplashPixels ../boot_ui/SplashPixels.cpp ${CMAKE_CURRENT_BINARY_DIR}/splash_owner.inc
  ${TEXT_GOLDEN_SOURCES}
  ${INSTRUMENTED}/RustUiRenderer.cpp ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp)
use_golden_fonts(BootSplashPixels ../boot_ui/SplashPixels.cpp)
set(PREPARED_TEXT_SOURCES
  ${REPO_ROOT}/lib/GfxRenderer/PreparedTextLines.cpp
  ${REPO_ROOT}/lib/GfxRenderer/PreparedUiLabel.cpp
  ${INSTRUMENTED}/PreparedScreenText.cpp ${CMAKE_CURRENT_SOURCE_DIR}/ScreenHeap.cpp)
target_sources(BootSplashPixels PRIVATE ${PREPARED_TEXT_SOURCES})
target_include_directories(BootSplashPixels PRIVATE ${CMAKE_CURRENT_BINARY_DIR} $<TARGET_PROPERTY:UiSceneTarget,INCLUDE_DIRECTORIES>)
target_compile_definitions(BootSplashPixels PRIVATE $<TARGET_PROPERTY:UiSceneTarget,COMPILE_DEFINITIONS>
  BOOT_OWNER_PIXELS XP_FFI_HOST_FAULT_INJECTION XP_FBF_COMPARE=1 TEST_DISPLAY_WIDTH=792 TEST_DISPLAY_HEIGHT=528)
target_compile_options(BootSplashPixels PRIVATE $<TARGET_PROPERTY:UiSceneTarget,COMPILE_OPTIONS> -UNDEBUG)
target_link_options(BootSplashPixels PRIVATE $<TARGET_PROPERTY:UiSceneTarget,LINK_OPTIONS>)
target_link_libraries(BootSplashPixels PRIVATE xp_ffi_host)
add_test(NAME BootSplashPixels COMMAND BootSplashPixels)

# The last native recorder of lists and simple screens, kept as the pixel oracle of the Rust screens.
set(RECORDER ${REPO_ROOT}/test/replay_ownership/reference/recorder)
add_custom_command(OUTPUT ${CMAKE_CURRENT_BINARY_DIR}/family_methods.inc
  ${CMAKE_CURRENT_BINARY_DIR}/passive_metrics.inc ${CMAKE_CURRENT_BINARY_DIR}/side_methods.inc ${CMAKE_CURRENT_BINARY_DIR}/caption_methods.inc ${CMAKE_CURRENT_BINARY_DIR}/header_services.inc ${CMAKE_CURRENT_BINARY_DIR}/release_simple.inc ${CMAKE_CURRENT_BINARY_DIR}/screen_header.inc ${CMAKE_CURRENT_BINARY_DIR}/list_leaves.inc ${CMAKE_CURRENT_BINARY_DIR}/clock_methods.inc ${CMAKE_CURRENT_BINARY_DIR}/theme_footers.inc
  ${CMAKE_CURRENT_BINARY_DIR}/presentation_methods.inc ${CMAKE_CURRENT_BINARY_DIR}/simple_owners.inc ${CMAKE_CURRENT_BINARY_DIR}/app_keyboard.inc ${CMAKE_CURRENT_BINARY_DIR}/splash_owner.inc
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/clock_methods.py ${REPO_ROOT}
          ${CMAKE_CURRENT_BINARY_DIR}/clock_methods.inc
  DEPENDS ${REPO_ROOT}/src/components/UIThemeTokens.h ${REPO_ROOT}/src/components/themes/BaseTheme.cpp
          clock_methods.py ListLeaves.inc ${REPO_ROOT}/src/activities/RustHeader.cpp ${RECORDER}/components/ScreenHeaderBands.cpp ${RECORDER}/components/SimpleBands.cpp ${REPO_ROOT}/src/components/ListLeaves.cpp
          ${THEME_ORACLE_INPUTS} ${REPO_ROOT}/test/keyboard_oracle/layout_instrument.py
          ${REPO_ROOT}/src/activities/util/KeyboardEntryActivity.cpp ${REPO_ROOT}/src/activities/util/KeyboardLayoutSet.h ${REPO_ROOT}/src/activities/RustActivityAdapter.cpp
          ${REPO_ROOT}/src/components/SimpleScreenPresentation.h
          ${REPO_ROOT}/src/components/SimpleScreenPresentation.cpp ${CMAKE_CURRENT_SOURCE_DIR}/sync_row.inc VERBATIM)
add_executable(ClockRolloverPixels ClockRolloverPixels.cpp ${CMAKE_CURRENT_BINARY_DIR}/clock_methods.inc
  ${INSTRUMENTED}/ParentHeader.cpp ${TEXT_GOLDEN_SOURCES}
  ${INSTRUMENTED}/RustUiRenderer.cpp ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp)
target_sources(ClockRolloverPixels PRIVATE ${PREPARED_TEXT_SOURCES})
target_include_directories(ClockRolloverPixels PRIVATE ${CMAKE_CURRENT_BINARY_DIR} ${REPO_ROOT}/freeink-sdk/libs/assets/Icons/include
  $<TARGET_PROPERTY:UiSceneTarget,INCLUDE_DIRECTORIES>)
target_compile_definitions(ClockRolloverPixels PRIVATE $<TARGET_PROPERTY:UiSceneTarget,COMPILE_DEFINITIONS>
  XP_FFI_HOST_FAULT_INJECTION XP_FBF_COMPARE=1 TEST_DISPLAY_WIDTH=792 TEST_DISPLAY_HEIGHT=528)
target_compile_options(ClockRolloverPixels PRIVATE $<TARGET_PROPERTY:UiSceneTarget,COMPILE_OPTIONS> -UNDEBUG)
target_link_options(ClockRolloverPixels PRIVATE $<TARGET_PROPERTY:UiSceneTarget,LINK_OPTIONS>)
target_link_libraries(ClockRolloverPixels PRIVATE xp_ffi_host)
add_test(NAME ClockRolloverPixels COMMAND ClockRolloverPixels)

# Compile profile constants against the pinned SDK in a TU independent of the renderer's HAL stub.
add_library(TextBoardProfiles STATIC TextProfile.cpp)
target_include_directories(TextBoardProfiles PRIVATE ${REPO_ROOT}/freeink-sdk/libs/hardware/BoardConfig/include
  ${REPO_ROOT}/test/display_trace/stubs ${REPO_ROOT}/test/display_trace)
target_compile_definitions(TextBoardProfiles PRIVATE FREEINK_DEVICE_X3=1)
add_executable(ThemeTextPixels ${CMAKE_CURRENT_BINARY_DIR}/caption_methods.inc ThemeTextPixels.cpp ProfileFontPixels.cpp ${CMAKE_CURRENT_BINARY_DIR}/theme_footers.inc
  ${CMAKE_CURRENT_BINARY_DIR}/clock_methods.inc ${INSTRUMENTED}/PreparedHeader.cpp
  ${TEXT_GOLDEN_SOURCES} ${PREPARED_TEXT_SOURCES} ${INSTRUMENTED}/RustUiRenderer.cpp
  ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp)
target_compile_definitions(ThemeTextPixels PRIVATE $<TARGET_PROPERTY:TextGolden,COMPILE_DEFINITIONS>
  TEST_THEME_PROFILES TEST_DISPLAY_WIDTH=800 TEST_DISPLAY_HEIGHT=552 XP_FBF_COMPARE=1 XP_FFI_HOST_FAULT_INJECTION)
target_include_directories(ThemeTextPixels PRIVATE ${CMAKE_CURRENT_BINARY_DIR} ${REPO_ROOT}/freeink-sdk/libs/assets/Icons/include
  $<TARGET_PROPERTY:UiSceneTarget,INCLUDE_DIRECTORIES> ${REPO_ROOT}/src/components)
target_compile_options(ThemeTextPixels PRIVATE $<TARGET_PROPERTY:UiSceneTarget,COMPILE_OPTIONS> -UNDEBUG)
target_link_options(ThemeTextPixels PRIVATE $<TARGET_PROPERTY:UiSceneTarget,LINK_OPTIONS>)
set(CAPTION_HOST ${CMAKE_CURRENT_BINARY_DIR}/libcaption_host${CMAKE_SHARED_LIBRARY_SUFFIX})
set(UI_SRC ${REPO_ROOT}/rust/crates/xp-ui/src)
file(GLOB CAPTION_STORAGE CONFIGURE_DEPENDS ${UI_SRC}/network/wifi_resources/*.rs)
add_custom_command(OUTPUT ${CAPTION_HOST}
  COMMAND ${XP_FFI_RUSTC} --edition 2021 --crate-type cdylib -O ${CMAKE_CURRENT_SOURCE_DIR}/caption.rs -o ${CAPTION_HOST}
  WORKING_DIRECTORY ${REPO_ROOT}/rust
  DEPENDS caption.rs ${UI_SRC}/theme.rs ${UI_SRC}/caption.rs ${UI_SRC}/scene.rs ${CAPTION_STORAGE})
set(PASSIVE_HOST ${CMAKE_CURRENT_BINARY_DIR}/passive)
add_custom_command(OUTPUT ${PASSIVE_HOST}
  COMMAND ${XP_FFI_RUSTC} --edition 2021 -O ${CMAKE_CURRENT_SOURCE_DIR}/passive.rs -o ${PASSIVE_HOST}
  DEPENDS passive.rs ${UI_SRC}/header.rs ${UI_SRC}/header/passive.rs ${UI_SRC}/theme.rs ${UI_SRC}/scene.rs ${CAPTION_STORAGE})
add_test(NAME RustPassivePixels COMMAND ${PASSIVE_HOST} $<TARGET_FILE:ThemeTextPixels>)
add_custom_target(CaptionHost DEPENDS ${CAPTION_HOST} ${PASSIVE_HOST})
add_dependencies(ThemeTextPixels CaptionHost)
target_link_libraries(ThemeTextPixels PRIVATE xp_ffi_host TextBoardProfiles ${CAPTION_HOST})
set(SIDE_HOST ${CMAKE_CURRENT_BINARY_DIR}/side_pixels)
add_custom_command(OUTPUT ${SIDE_HOST}
  COMMAND ${XP_FFI_RUSTC} --edition 2021 -O ${CMAKE_CURRENT_SOURCE_DIR}/side_pixels.rs -o ${SIDE_HOST}
  WORKING_DIRECTORY ${REPO_ROOT}/rust
  DEPENDS side_pixels.rs ${UI_SRC}/theme.rs ${UI_SRC}/side.rs ${UI_SRC}/scene.rs)
add_custom_target(SideHost DEPENDS ${SIDE_HOST})
add_dependencies(ThemeTextPixels SideHost)
add_test(NAME RustSidePixels COMMAND ${SIDE_HOST} $<TARGET_FILE:ThemeTextPixels>)
add_test(NAME RustCaptionPixels COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/caption_pixels.py
  $<TARGET_FILE:ThemeTextPixels> rust-captions)
add_test(NAME ThemeTextPixels COMMAND ThemeTextPixels)
add_test(NAME ThemeFamily COMMAND ${Python3_EXECUTABLE} ${REPO_ROOT}/test/ui_settings/test_theme_family.py
  $<TARGET_FILE:ThemeTextPixels>)
add_test(NAME HeaderFamilyPixels COMMAND ${Python3_EXECUTABLE} ${REPO_ROOT}/test/ui_header/header_family.py
  $<TARGET_FILE:ThemeTextPixels>)
add_test(NAME ThemeCaptionPixels COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/caption_pixels.py
  $<TARGET_FILE:ThemeTextPixels>)
set(PSRAM_TEXT_PROFILES sticky xteink_x4_pro xteink_x4_classic metalio_eink4 m5stack_paper_mono eego_a4 picco)
foreach(profile IN LISTS PSRAM_TEXT_PROFILES)
  add_test(NAME VectorTextDeclines_${profile} COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/profile_fonts.py
    $<TARGET_FILE:ThemeTextPixels> ${profile} vector ${REPO_ROOT}/lib/EpdFont/builtinFonts/source/NotoSans/NotoSans-Regular.ttf)
endforeach()
foreach(profile xteink_x3 xteink_x3_uc8279 xteink_x4 ${PSRAM_TEXT_PROFILES})
  add_test(NAME ResidentTextPixels_${profile} COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/profile_fonts.py
    $<TARGET_FILE:ThemeTextPixels> ${profile} sd ${CMAKE_CURRENT_SOURCE_DIR}/fonts/NotoSansHebrew_14.cpfont.gz)
endforeach()
add_test(NAME PreparedColdBidiFailure COMMAND ThemeTextPixels bidi-fault)
add_test(NAME ScreenBandMetricEntries COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/metric_entries.py
  ${REPO_ROOT} ${INSTRUMENTED})
add_test(NAME ScreenBandHeapGuard COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/heap_guard.py
  $<TARGET_FILE:ThemeTextPixels>)

# Only the screen fixtures enter the UC8253 diagnostic Rust path. Other host
# binaries retain the ordinary app-test archive and their existing paint callbacks.
set(COMPARE_TARGET_DIR ${CMAKE_BINARY_DIR}/xp-ffi-compare)
set(COMPARE_ARCHIVE ${COMPARE_TARGET_DIR}/${XP_FFI_HOST_TRIPLE}/release/libxp_ffi.a)
add_custom_target(simple_compare_archive
  COMMAND ${CMAKE_COMMAND} -E env --unset=MAKEFLAGS --unset=MFLAGS --unset=CARGO_MAKEFLAGS
    CARGO_TARGET_DIR=${COMPARE_TARGET_DIR} ${XP_FFI_HOST_PROFILE} ${XP_FFI_CARGO} build
    --manifest-path ${XP_FFI_HOST_WORKSPACE}/Cargo.toml -p xp-ffi --release --locked
    --target ${XP_FFI_HOST_TRIPLE} --features "${XP_FFI_HOST_FEATURES},simple-band-compare,xp-ui/host-publish-observer" ${XP_FFI_HOST_CARGO_ARGS}
  BYPRODUCTS ${COMPARE_ARCHIVE} VERBATIM)
# A downstream binding for the production shared list kit, independent of app-test.
set(view_dir "${CMAKE_CURRENT_BINARY_DIR}/list-view")
set(view_archive "${view_dir}/release/libfixture_list_view.a")
add_custom_target(fixture_list_archive
  COMMAND ${CMAKE_COMMAND} -E env --unset=MAKEFLAGS --unset=MFLAGS --unset=CARGO_MAKEFLAGS
    ${XP_FFI_HOST_PROFILE} ${XP_FFI_CARGO} build --release --locked
    --manifest-path ${REPO_ROOT}/test/ui_settings/view/Cargo.toml --target-dir ${view_dir}
  WORKING_DIRECTORY ${REPO_ROOT}/rust
  BYPRODUCTS ${view_archive} VERBATIM)

# Both Rust archives define xp-ui's C API. Resolve the fixture's references
# against its own build before hiding everything except its adapter.
function(add_list_view_fixture archive)
  set(object "${view_dir}/fixture_list_view.o")
  if(APPLE)
    add_custom_command(OUTPUT "${object}"
      COMMAND ${CMAKE_C_COMPILER} -nostdlib -r -Wl,-all_load,-exported_symbol,_fixture_list_view
        "${archive}" -o "${object}"
      DEPENDS fixture_list_archive "${archive}" VERBATIM)
  else()
    # A COMDAT group can discard xp-ffi's unwind reference even after objcopy
    # makes the fixture's DW.ref.rust_eh_personality local.
    add_custom_command(OUTPUT "${object}"
      COMMAND ${CMAKE_C_COMPILER} -nostdlib -r -Wl,--force-group-allocation,--whole-archive
        "${archive}" -Wl,--no-whole-archive -o "${object}"
      COMMAND ${CMAKE_OBJCOPY} --keep-global-symbol fixture_list_view "${object}"
      DEPENDS fixture_list_archive "${archive}" VERBATIM)
  endif()
  add_custom_target(fixture_list_object DEPENDS "${object}")
  add_library(fixture_list_view INTERFACE)
  add_dependencies(fixture_list_view fixture_list_object)
  target_link_libraries(fixture_list_view INTERFACE "${object}")
  add_test(NAME fixture_list_view_exports COMMAND ${CMAKE_COMMAND}
    "-DNM=${CMAKE_NM}" "-DREADELF=${CMAKE_READELF}" "-DOBJECT=${object}"
    -P "${REPO_ROOT}/test/ui_settings/view/exports.cmake")
endfunction()
add_list_view_fixture("${view_archive}")

add_library(simple_compare_host INTERFACE)
add_dependencies(simple_compare_host simple_compare_archive xp_ffi_host_i18n)
target_sources(simple_compare_host INTERFACE $<TARGET_PROPERTY:xp_ffi_host,INTERFACE_SOURCES>)
target_include_directories(simple_compare_host INTERFACE $<TARGET_PROPERTY:xp_ffi_host,INTERFACE_INCLUDE_DIRECTORIES>)
target_compile_definitions(simple_compare_host INTERFACE XP_FBF_COMPARE=1 XP_FFI_HOST_FAULT_INJECTION $<TARGET_PROPERTY:xp_ffi_host,INTERFACE_COMPILE_DEFINITIONS>)
target_link_libraries(simple_compare_host INTERFACE ${COMPARE_ARCHIVE})

foreach(chrome ScreenBandChrome ScreenBandChromeX3)
  add_library(${chrome} STATIC ${PREPARED_TEXT_SOURCES} ChromeFixture.cpp PreviewFixture.cpp
    ${CMAKE_CURRENT_BINARY_DIR}/status_native.inc ${CMAKE_CURRENT_BINARY_DIR}/status_spec.inc
    ${CMAKE_CURRENT_BINARY_DIR}/simple_owners.inc ${REPO_ROOT}/src/components/PreparedHeader.cpp)
  target_include_directories(${chrome} PRIVATE ${CMAKE_CURRENT_BINARY_DIR}
    ${REPO_ROOT}/freeink-sdk/libs/assets/Icons/include $<TARGET_PROPERTY:UiSceneTarget,INCLUDE_DIRECTORIES>)
  target_compile_definitions(${chrome} PRIVATE XP_FBF_COMPARE=1 $<TARGET_PROPERTY:UiSceneTarget,COMPILE_DEFINITIONS>)
  target_compile_options(${chrome} PRIVATE $<TARGET_PROPERTY:UiSceneTarget,COMPILE_OPTIONS> -UNDEBUG)
  target_link_libraries(${chrome} PRIVATE simple_compare_host)
endforeach()
target_sources(ScreenBandChromeX3 PRIVATE
  ${CMAKE_CURRENT_BINARY_DIR}/release_simple.inc ${CMAKE_CURRENT_BINARY_DIR}/screen_header.inc
  ${RECORDER}/components/ListBandPresentation.cpp ${RECORDER}/util/QrUtils.cpp
  ${REPO_ROOT}/src/components/UiPlanMetrics.cpp ${REPO_ROOT}/test/dlg_legacy/qrcode.c)
target_include_directories(ScreenBandChromeX3 BEFORE PRIVATE ${RECORDER} ${REPO_ROOT}/test/dlg_legacy)
target_compile_definitions(ScreenBandChromeX3 PUBLIC XP_HOME_BAND_TEST TEST_DISPLAY_WIDTH=792 TEST_DISPLAY_HEIGHT=528 PRIVATE APP_OWNER_PIXELS)

if(NOT APPLE)
  # ScreenHeap.cpp defines the __wrap_* hooks, so the flags go only where it is linked.
  # The libraries pass them as link items: targets that copy UiSceneTarget's
  # LINK_OPTIONS without ScreenHeap.cpp must not receive them.
  foreach(target BootSplashPixels ClockRolloverPixels ThemeTextPixels)
    target_link_options(${target} PRIVATE LINKER:--wrap=malloc LINKER:--wrap=calloc LINKER:--wrap=realloc)
  endforeach()
  foreach(chrome ScreenBandChrome ScreenBandChromeX3)
    target_link_libraries(${chrome} INTERFACE -Wl,--wrap=malloc,--wrap=calloc,--wrap=realloc)
  endforeach()
endif()

set(LIBRARY_HEADER_TEST ${REPO_ROOT}/test/ui_header)
add_custom_command(OUTPUT ${CMAKE_CURRENT_BINARY_DIR}/library_methods.inc
  COMMAND ${Python3_EXECUTABLE} ${LIBRARY_HEADER_TEST}/library_methods.py ${REPO_ROOT}
    ${CMAKE_CURRENT_BINARY_DIR}/library_methods.inc
  DEPENDS ${LIBRARY_HEADER_TEST}/library_methods.py ${LIBRARY_HEADER_TEST}/native_oracle/library-paint-header.txt
    ${REPO_ROOT}/src/activities/library/LibraryPhysical.cpp VERBATIM)
add_executable(LibraryHeaderPixels ${LIBRARY_HEADER_TEST}/library_pixels.cpp ${TEXT_GOLDEN_SOURCES}
  ${CMAKE_CURRENT_BINARY_DIR}/library_methods.inc ${REPO_ROOT}/src/components/UiHeader.cpp
  ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp)
target_include_directories(LibraryHeaderPixels PRIVATE $<TARGET_PROPERTY:TextGolden,INCLUDE_DIRECTORIES>
  ${CMAKE_CURRENT_BINARY_DIR} ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/include
  ${REPO_ROOT}/freeink-sdk/libs/assets/Icons/include)
target_compile_definitions(LibraryHeaderPixels PRIVATE $<TARGET_PROPERTY:TextGolden,COMPILE_DEFINITIONS>
  LIBRARY_HEADER_FAULT_TEST=1)
target_compile_options(LibraryHeaderPixels PRIVATE $<TARGET_PROPERTY:TextGolden,COMPILE_OPTIONS> -UNDEBUG)
target_link_options(LibraryHeaderPixels PRIVATE $<TARGET_PROPERTY:TextGolden,LINK_OPTIONS>)
target_link_libraries(LibraryHeaderPixels PRIVATE xp_ffi_host)
add_test(NAME LibraryHeaderPixels COMMAND ${Python3_EXECUTABLE} ${LIBRARY_HEADER_TEST}/library_pixels.py
  $<TARGET_FILE:LibraryHeaderPixels>)

# Native status drawing remains the oracle for the Rust EPUB composer.
add_custom_command(OUTPUT ${CMAKE_CURRENT_BINARY_DIR}/status_spec.inc ${CMAKE_CURRENT_BINARY_DIR}/status_native.inc
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/status_methods.py ${REPO_ROOT} ${CMAKE_CURRENT_BINARY_DIR}
  DEPENDS status_methods.py status_parent.inc ${REPO_ROOT}/test/reader_lifecycle/test_popup_resource.py
    ${THEME_ORACLE_INPUTS} ${REPO_ROOT}/src/CrossPointSettings.h
    ${REPO_ROOT}/src/activities/reader/RustEpubResources.cpp ${REPO_ROOT}/src/components/StatusLayout.h VERBATIM)
add_executable(ReaderStatusPixels StatusPixels.cpp ${TEXT_GOLDEN_SOURCES}
  ${CMAKE_CURRENT_BINARY_DIR}/status_spec.inc ${CMAKE_CURRENT_BINARY_DIR}/status_native.inc)
target_include_directories(ReaderStatusPixels BEFORE PRIVATE status_stubs ${CMAKE_CURRENT_BINARY_DIR})
target_include_directories(ReaderStatusPixels PRIVATE $<TARGET_PROPERTY:TextGolden,INCLUDE_DIRECTORIES>)
target_compile_definitions(ReaderStatusPixels PRIVATE TEST_THEME_PROFILES $<TARGET_PROPERTY:TextGolden,COMPILE_DEFINITIONS>
  XP_FFI_HOST_FAULT_INJECTION TEST_DISPLAY_WIDTH=528 TEST_DISPLAY_HEIGHT=792)
target_compile_options(ReaderStatusPixels PRIVATE $<TARGET_PROPERTY:TextGolden,COMPILE_OPTIONS> -UNDEBUG)
target_link_options(ReaderStatusPixels PRIVATE $<TARGET_PROPERTY:TextGolden,LINK_OPTIONS>)
target_link_libraries(ReaderStatusPixels PRIVATE xp_ffi_host)
add_test(NAME ReaderStatusPixels COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/status_pixels.py
  $<TARGET_FILE:ReaderStatusPixels>)

add_test(NAME StatusBatteryPixels COMMAND ReaderStatusPixels --battery)
add_test(NAME ReaderStatusDispatch COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/status_dispatch.py
  ${REPO_ROOT})

# Parent native painter and metrics, current facts reader.
add_custom_command(OUTPUT ${CMAKE_CURRENT_BINARY_DIR}/popup_native.inc
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/popup_methods.py ${REPO_ROOT}
    ${CMAKE_CURRENT_BINARY_DIR}/popup_native.inc
  DEPENDS popup_methods.py ${REPO_ROOT}/test/reader_lifecycle/test_popup_resource.py
    ${THEME_ORACLE_INPUTS}
    ${REPO_ROOT}/src/activities/RustAppResources.cpp VERBATIM)
add_executable(ReaderPopupPixels PopupPixels.cpp ${TEXT_GOLDEN_SOURCES} ${CMAKE_CURRENT_BINARY_DIR}/popup_native.inc)
target_include_directories(ReaderPopupPixels BEFORE PRIVATE status_stubs ${CMAKE_CURRENT_BINARY_DIR})
target_include_directories(ReaderPopupPixels PRIVATE $<TARGET_PROPERTY:TextGolden,INCLUDE_DIRECTORIES>)
target_compile_definitions(ReaderPopupPixels PRIVATE $<TARGET_PROPERTY:TextGolden,COMPILE_DEFINITIONS>
  TEST_DISPLAY_WIDTH=528 TEST_DISPLAY_HEIGHT=792)
target_compile_options(ReaderPopupPixels PRIVATE $<TARGET_PROPERTY:TextGolden,COMPILE_OPTIONS> -UNDEBUG)
target_link_options(ReaderPopupPixels PRIVATE $<TARGET_PROPERTY:TextGolden,LINK_OPTIONS>)
target_link_libraries(ReaderPopupPixels PRIVATE xp_ffi_host)
add_test(NAME ReaderPopupPixels COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/status_pixels.py
  $<TARGET_FILE:ReaderPopupPixels>)
add_test(NAME ReaderPopupStripOriginRejection COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/popup_strip_rejection.py $<TARGET_FILE:ReaderPopupPixels>)
add_test(NAME ReaderPopupProgress COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/popup_progress.py
  ${REPO_ROOT})
add_test(NAME ReaderPopupDispatch COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/popup_dispatch.py
  ${REPO_ROOT})

# Compare the reader error painter with the real native clipped text operation.
add_executable(ReaderErrorPixels ErrorPixels.cpp ${TEXT_GOLDEN_SOURCES}
  ${INSTRUMENTED}/RustUiRenderer.cpp
  ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp)
target_include_directories(ReaderErrorPixels BEFORE PRIVATE status_stubs ${CMAKE_CURRENT_BINARY_DIR})
target_include_directories(ReaderErrorPixels PRIVATE $<TARGET_PROPERTY:UiSceneTarget,INCLUDE_DIRECTORIES>)
target_compile_definitions(ReaderErrorPixels PRIVATE $<TARGET_PROPERTY:ReaderPopupPixels,COMPILE_DEFINITIONS>)
target_compile_options(ReaderErrorPixels PRIVATE $<TARGET_PROPERTY:ReaderPopupPixels,COMPILE_OPTIONS>)
target_link_options(ReaderErrorPixels PRIVATE $<TARGET_PROPERTY:TextGolden,LINK_OPTIONS>)
target_link_libraries(ReaderErrorPixels PRIVATE xp_ffi_host)
add_test(NAME ReaderErrorPixels COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/status_pixels.py
  $<TARGET_FILE:ReaderErrorPixels>)
add_test(NAME ReaderErrorDispatch COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/error_dispatch.py
  ${REPO_ROOT})

add_executable(AppScreenOwners AppScreenOwners.cpp ${REPO_ROOT}/src/activities/reader/ReaderIconData.cpp SdGlyphGuard.cpp ../boot_ui/CrashBands.cpp ${TEXT_GOLDEN_SOURCES}
  ${INSTRUMENTED}/RustUiRenderer.cpp ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp)
use_golden_fonts(AppScreenOwners AppScreenOwners.cpp)
target_include_directories(AppScreenOwners PRIVATE $<TARGET_PROPERTY:ScreenBandChromeX3,INCLUDE_DIRECTORIES>
  ${REPO_ROOT}/test/ui_runtime)
target_compile_definitions(AppScreenOwners PRIVATE $<TARGET_PROPERTY:ScreenBandChromeX3,COMPILE_DEFINITIONS>)
target_compile_options(AppScreenOwners PRIVATE $<TARGET_PROPERTY:ScreenBandChromeX3,COMPILE_OPTIONS>)
target_link_options(AppScreenOwners PRIVATE $<TARGET_PROPERTY:UiSceneTarget,LINK_OPTIONS>)
target_link_libraries(AppScreenOwners PRIVATE ScreenBandChromeX3 simple_compare_host)
set(screen_id 0)
foreach(screen Keyboard SettingsRoot NetworkModes Confirmation StartupMessage Crash Interval)
  add_test(NAME AppScreenOwner${screen} COMMAND AppScreenOwners ${screen_id})
  if(screen MATCHES "SettingsRoot|NetworkModes")
    add_test(NAME ReleaseScreenOwner${screen} COMMAND AppScreenOwners ${screen_id} release)
  endif()
  math(EXPR screen_id "${screen_id}+1")
endforeach()
if(TARGET SettingsTarget OR NOT CMAKE_SOURCE_DIR STREQUAL CMAKE_CURRENT_SOURCE_DIR)
  add_test(NAME SimpleScreenOwnerMatrix COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/owner_matrix.py
    $<TARGET_FILE:AppScreenOwners> $<TARGET_FILE:SettingsTarget> $<TARGET_FILE:BootSplashPixels>)
endif()

if(NOT CMAKE_SOURCE_DIR STREQUAL CMAKE_CURRENT_SOURCE_DIR)
  add_executable(HomeListBands HomeListBands.cpp SdGlyphGuard.cpp ${TEXT_GOLDEN_SOURCES} ${RECORDER}/components/ListBandPresentation.cpp ${REPO_ROOT}/src/components/UiPlanMetrics.cpp
    ${PREPARED_TEXT_SOURCES} ${INSTRUMENTED}/RustUiRenderer.cpp ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp)
  target_sources(HomeListBands PRIVATE ${REPO_ROOT}/src/components/PreparedHeader.cpp
    ${CMAKE_CURRENT_BINARY_DIR}/clock_methods.inc ${CMAKE_CURRENT_BINARY_DIR}/theme_footers.inc)
  target_include_directories(HomeListBands PRIVATE ${RECORDER} ${CMAKE_CURRENT_BINARY_DIR}
    ${REPO_ROOT}/freeink-sdk/libs/assets/Icons/include $<TARGET_PROPERTY:UiSceneTarget,INCLUDE_DIRECTORIES>)
  target_compile_definitions(HomeListBands PRIVATE $<TARGET_PROPERTY:UiSceneTarget,COMPILE_DEFINITIONS>
    XP_FFI_HOST_FAULT_INJECTION XP_FBF_COMPARE=1 XP_HOME_BAND_TEST TEST_DISPLAY_WIDTH=792 TEST_DISPLAY_HEIGHT=528)
  target_compile_options(HomeListBands PRIVATE $<TARGET_PROPERTY:UiSceneTarget,COMPILE_OPTIONS>)
  target_link_options(HomeListBands PRIVATE $<TARGET_PROPERTY:BootSplashPixels,LINK_OPTIONS>)
  target_link_libraries(HomeListBands PRIVATE simple_compare_host fixture_list_view)
  add_dependencies(HomeListBands home_test_bins)
  add_test(NAME SdGlyphLists COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/home_band_pixels.py
    ${CMAKE_BINARY_DIR}/home_ui/rust-bins/debug/home-view $<TARGET_FILE:HomeListBands> guard)
  add_test(NAME SdGlyphSettings COMMAND AppScreenOwners 1 guard)
  add_test(NAME SdGlyphNetwork COMMAND AppScreenOwners 2 guard)
  include(retained/Retained.cmake)
  add_test(NAME HomeListBands COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/home_band_pixels.py
    ${CMAKE_BINARY_DIR}/home_ui/rust-bins/debug/home-view $<TARGET_FILE:HomeListBands>)
endif()

add_executable(FrontPixels FrontPixels.cpp SdGlyphGuard.cpp ${CMAKE_CURRENT_BINARY_DIR}/theme_footers.inc
  ${CMAKE_CURRENT_BINARY_DIR}/clock_methods.inc ${REPO_ROOT}/src/components/PreparedHeader.cpp ${REPO_ROOT}/src/components/UiPlanMetrics.cpp
  ${TEXT_GOLDEN_SOURCES} ${PREPARED_TEXT_SOURCES} ${INSTRUMENTED}/RustUiRenderer.cpp
  ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp)
target_compile_definitions(FrontPixels PRIVATE XP_HOME_BAND_TEST $<TARGET_PROPERTY:ThemeTextPixels,COMPILE_DEFINITIONS>)
target_include_directories(FrontPixels PRIVATE ${RECORDER} $<TARGET_PROPERTY:ThemeTextPixels,INCLUDE_DIRECTORIES>)
target_compile_options(FrontPixels PRIVATE $<TARGET_PROPERTY:ThemeTextPixels,COMPILE_OPTIONS>)
target_link_options(FrontPixels PRIVATE $<TARGET_PROPERTY:ThemeTextPixels,LINK_OPTIONS>)
set(front_host ${CMAKE_CURRENT_BINARY_DIR}/front)
set(front_archive ${front_host}/target/${XP_FFI_HOST_TRIPLE}/release/libxp_ffi.a)
add_custom_target(front_archive_build
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/front_host.py ${REPO_ROOT} ${front_host}
  COMMAND ${CMAKE_COMMAND} -E env --unset=MAKEFLAGS --unset=MFLAGS --unset=CARGO_MAKEFLAGS
    CARGO_TARGET_DIR=${front_host}/target ${XP_FFI_HOST_PROFILE} ${XP_FFI_CARGO} build
    --manifest-path ${front_host}/rust/Cargo.toml -p xp-ffi --release --locked
    --target ${XP_FFI_HOST_TRIPLE} --features "chapter-test,app-test,sd-font-catalog,display-uc8253,simple-band-compare"
    ${XP_FFI_HOST_CARGO_ARGS}
  BYPRODUCTS ${front_archive} VERBATIM)
add_dependencies(FrontPixels front_archive_build xp_ffi_host_i18n)
target_sources(FrontPixels PRIVATE $<TARGET_PROPERTY:xp_ffi_host,INTERFACE_SOURCES>)
target_compile_definitions(FrontPixels PRIVATE XP_FBF_COMPARE=1 XP_FFI_HOST_FAULT_INJECTION)
target_link_libraries(FrontPixels PRIVATE ${front_archive} TextBoardProfiles)
add_test(NAME FrontPixels COMMAND FrontPixels)
add_custom_command(OUTPUT ${CMAKE_CURRENT_BINARY_DIR}/draw_methods.inc ${CMAKE_CURRENT_BINARY_DIR}/draw_cover.inc
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/draw_methods.py ${REPO_ROOT} ${CMAKE_CURRENT_BINARY_DIR}/draw_methods.inc
  DEPENDS draw_methods.py ../reader_lifecycle/extract.py ../home1/frozen/DetailsSurface.cpp
    ${REPO_ROOT}/src/activities/RustAppResources.cpp
    ${REPO_ROOT}/src/activities/util/DetailsRaster.cpp ${REPO_ROOT}/src/components/themes/BaseTheme.cpp
    ${REPO_ROOT}/src/components/UiAppHelpers.h ${REPO_ROOT}/src/activities/settings/TextSettingsStorage.cpp
    ${REPO_ROOT}/src/components/ListLeaves.cpp VERBATIM)
target_sources(FrontPixels PRIVATE ${CMAKE_CURRENT_BINARY_DIR}/draw_methods.inc)
add_test(NAME DrawFacts COMMAND FrontPixels facts)
add_test(NAME DrawInputs COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/draw_inputs/check.py)
add_test(NAME DrawGeometry COMMAND FrontPixels geometry)

if(COMMAND xp_test_lanes)
  xp_test_lanes()
endif()

add_test(NAME ReaderStatusReadings COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/status_readings.py)
add_test(NAME DrawCursor COMMAND FrontPixels cursor)
