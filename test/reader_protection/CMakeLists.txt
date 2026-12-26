add_test(NAME reader_protection_parity
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run.py
    ${XP_READER_SHIPPING_ARGS} --build ${CMAKE_CURRENT_BINARY_DIR}/protection)
add_test(NAME reader_protection_reclaim_order
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/reclaim_order.py
    --build ${CMAKE_CURRENT_BINARY_DIR}/pressure)
add_test(NAME reader_protection_name_hash
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/name_hash.py)
add_test(NAME reader_protection_facade
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/facade.py
    ${CMAKE_CURRENT_BINARY_DIR}/facade)
