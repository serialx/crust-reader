# Keep the shipping checks on their original offline release build.
set(reader_root "${CMAKE_BINARY_DIR}/reader-archives")
set(XP_READER_ARCHIVE_shipping "${reader_root}/shipping/release/libxp_ffi.a")
add_custom_target(xp_reader_archive_shipping ALL
  COMMAND ${CMAKE_COMMAND} -E env ${XP_FFI_CARGO} build --offline --locked --release --manifest-path ${REPO_ROOT}/rust/Cargo.toml
    --target-dir "${reader_root}/shipping" -p xp-ffi --features "chapter-test,sd-font-catalog"
  WORKING_DIRECTORY ${REPO_ROOT}/rust
  BYPRODUCTS "${XP_READER_ARCHIVE_shipping}" VERBATIM)
set(XP_READER_SHIPPING_ARGS --archive "${XP_READER_ARCHIVE_shipping}")

# Keep the second Ninja slot free while the shared directory is locked.
if(CMAKE_GENERATOR MATCHES "Ninja")
  set_property(GLOBAL APPEND PROPERTY JOB_POOLS xp_reader_cargo=1)
  set(reader_pool JOB_POOL xp_reader_cargo)
endif()

function(xp_reader_archive variant features)
  set(archive "${reader_root}/${variant}/libxp_ffi_${variant}.a")
  add_custom_target(xp_reader_archive_${variant} ALL
    COMMAND ${CMAKE_COMMAND} -E env ${XP_FFI_HOST_PROFILE} ${ARGN}
      ${CMAKE_COMMAND} "-DCARGO=${XP_FFI_CARGO}" "-DRUSTC=${XP_FFI_RUSTC}"
      "-DTARGET_DIR=${reader_root}/target" "-DARCHIVE=${archive}" "-DFEATURES=${features}"
      "-DVARIANT=${variant}" -P ${CMAKE_CURRENT_FUNCTION_LIST_DIR}/build_reader_archive.cmake
    WORKING_DIRECTORY ${REPO_ROOT}/rust
    BYPRODUCTS "${archive}" ${reader_pool} VERBATIM)
  set(XP_READER_ARCHIVE_${variant} "${archive}" PARENT_SCOPE)
endfunction()

xp_reader_archive(app "app-test,sd-font-catalog")
xp_reader_archive(strips "app-test,sd-font-catalog,reader-strips")
xp_reader_archive(catalog_off "app-test")

xp_reader_archive(i18n_all "sd-font-catalog" XP_I18N_BUILTIN_LANGS=all XP_I18N_STRIP_UNUSED=0)
xp_reader_archive(i18n_en_fr "sd-font-catalog" XP_I18N_BUILTIN_LANGS=EN,FR XP_I18N_STRIP_UNUSED=0)
xp_reader_archive(i18n_stripped "sd-font-catalog" XP_I18N_BUILTIN_LANGS=all XP_I18N_STRIP_UNUSED=1)
