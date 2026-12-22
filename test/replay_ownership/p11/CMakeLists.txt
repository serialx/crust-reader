set(text_source ${REPO_ROOT}/src/activities/settings/TextSettingsBands)
set(view ${REPO_ROOT}/rust/crates/xp-ffi/src/app/epub/children/text/view)
add_custom_command(OUTPUT probe.o fixture.inc
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/extract.py
  COMMAND ${XP_FFI_RUSTC} --edition=2021 --crate-type=lib --emit=obj -O -C panic=abort
    --cfg feature=\"band-only\" probe.rs -o probe.o
  DEPENDS extract.py probe.rs ../h5/Fixture.h ../h5/extract.py
    ${text_source}.cpp ${text_source}.h ${view}.rs ${view}/replay.rs
    ${REPO_ROOT}/src/components/ListBandPresentation.cpp ${REPO_ROOT}/src/components/ListBandPresentation.h
    ${REPO_ROOT}/rust/crates/xp-ui/src/scene.rs VERBATIM)
add_executable(replay_text_settings Text.cpp probe.o fixture.inc)
target_include_directories(replay_text_settings PRIVATE ${CMAKE_CURRENT_SOURCE_DIR} ${CMAKE_CURRENT_BINARY_DIR} ${REPO_ROOT}/lib/GfxRenderer)
target_compile_definitions(replay_text_settings PRIVATE FREEINK_DEVICE_X3=1)
target_link_libraries(replay_text_settings PRIVATE xp_ffi_host)
add_test(NAME replay_text_settings COMMAND replay_text_settings)
