add_test(NAME hal_policy_oracle COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run.py
  --archive ${XP_FFI_HOST_ARCHIVE})
add_executable(HalPolicyAbi abi.cpp)
target_link_libraries(HalPolicyAbi PRIVATE xp_ffi_host)
target_compile_options(HalPolicyAbi PRIVATE -UNDEBUG)
add_test(NAME hal_policy_abi COMMAND HalPolicyAbi)

set(hardware ${CMAKE_CURRENT_SOURCE_DIR}/../../freeink-sdk/libs/hardware)
foreach(driver SDCardManager UsbMassStorage)
  add_test(NAME storage_${driver} COMMAND sh ${hardware}/${driver}/test/host/run.sh)
endforeach()
add_executable(StorageReplacement replacement.cpp ${hardware}/SDCardManager/src/SDCardManager.cpp)
target_include_directories(StorageReplacement PRIVATE ${hardware}/SDCardManager/test/host/stubs
  ${hardware}/SDCardManager/include)
target_compile_options(StorageReplacement PRIVATE -UNDEBUG)
add_test(NAME storage_replacement COMMAND StorageReplacement)
add_test(NAME device_secret_order COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/../device_secret/run.py)

add_test(NAME x3_gauge_overlap COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/gauge/run.py
  ${CMAKE_CXX_COMPILER})
