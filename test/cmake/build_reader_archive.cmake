# Cargo unlocks before we can copy libxp_ffi.a. Keep the shared output and
# generated translations locked until this variant has both of its files.
cmake_minimum_required(VERSION 3.20)
file(LOCK "${TARGET_DIR}" DIRECTORY)
set(release "${TARGET_DIR}/release")
set(build "${CARGO}" build --locked --release --target-dir "${TARGET_DIR}" --features "${FEATURES}")

if(VARIANT MATCHES "^i18n_")
  # The oracle calls only the production i18n exports. Build their exact
  # xp-core tables with Cargo, then link just that FFI module against them.
  # The native linker needs machine code in the rlib, not LLVM bitcode.
  set(ENV{CARGO_PROFILE_RELEASE_LTO} off)
  execute_process(COMMAND ${build} -p xp-core COMMAND_ERROR_IS_FATAL ANY)
  execute_process(COMMAND "${RUSTC}" --edition=2021 --crate-type=staticlib -C panic=abort -C opt-level=z
    -L "dependency=${release}/deps" --extern "xp_core=${release}/libxp_core.rlib"
    crates/xp-ffi/src/i18n.rs -o "${release}/libi18n.a" COMMAND_ERROR_IS_FATAL ANY)
  configure_file("${release}/libi18n.a" "${ARCHIVE}" COPYONLY)
  return()
endif()

# Lifecycle tests look beside the archive for build/xp-core-*/out/I18nKeys.h.
# Only this build's OUT_DIR is valid, even when other variants are cached.
execute_process(COMMAND ${build} -p xp-ffi --message-format=json-render-diagnostics
  OUTPUT_VARIABLE messages COMMAND_ERROR_IS_FATAL ANY)
string(REPLACE "\n" ";" messages "${messages}")
foreach(message IN LISTS messages)
  if(message MATCHES "build-script-executed")
    string(JSON out GET "${message}" out_dir)
    if(EXISTS "${out}/I18nKeys.h")
      get_filename_component(dest "${ARCHIVE}" DIRECTORY)
      configure_file("${out}/I18nKeys.h" "${dest}/build/xp-core-${VARIANT}/out/I18nKeys.h" COPYONLY)
      configure_file("${release}/libxp_ffi.a" "${ARCHIVE}" COPYONLY)
      return()
    endif()
  endif()
endforeach()
message(FATAL_ERROR "No generated I18nKeys.h for ${VARIANT}")
