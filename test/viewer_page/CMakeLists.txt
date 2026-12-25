# The Rust page of the picture viewer against the C++ of 6d07ff598.
# The two C++ sides use different Bitmap classes, so each needs its own include path.
set(bmp_test ${REPO_ROOT}/test/bmp_to_bmp)
add_library(viewer_page_parent OBJECT parent.cpp reference/ViewerImagePresentation.cpp
  ${bmp_test}/reference/Bitmap.cpp ${bmp_test}/reference/Quantize.cpp)
target_include_directories(viewer_page_parent PRIVATE stubs ${bmp_test}/diff/stubs ${bmp_test}/reference
  ${REPO_ROOT}/lib/GfxRenderer ${REPO_ROOT}/lib/Memory ${REPO_ROOT}/rust/crates/xp-ffi/include)
target_compile_definitions(viewer_page_parent PRIVATE Bitmap=ParentBitmap CROSSPOINT_ACCELERATED_IMAGES=0
  FREEINK_DRIVER_UC8253_X3=1 CONFIG_IDF_TARGET_ESP32C3=1)
add_executable(ViewerPageDiff main.cpp rust.cpp $<TARGET_OBJECTS:viewer_page_parent>
  ${REPO_ROOT}/lib/GfxRenderer/Bitmap.cpp)
target_include_directories(ViewerPageDiff BEFORE PRIVATE ${bmp_test}/diff/stubs)
target_include_directories(ViewerPageDiff PRIVATE ${REPO_ROOT}/lib/GfxRenderer ${REPO_ROOT}/lib/Memory)
target_compile_definitions(ViewerPageDiff PRIVATE XP_FFI_HOST_BLOCK_HOOK CROSSPOINT_ACCELERATED_IMAGES=0)
target_link_libraries(ViewerPageDiff PRIVATE crosspoint_test_common)
foreach(part RANGE 3)
  foreach(what IN ITEMS sizes refused streams)
    add_test(NAME "ViewerPageDiff ${what} ${part}" COMMAND ViewerPageDiff ${what} ${part})
  endforeach()
endforeach()
