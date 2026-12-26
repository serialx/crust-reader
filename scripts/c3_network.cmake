# Run once after ESP-IDF has registered its components and mbedTLS targets.
# The global switch would also slow FreeRTOS and the reader's page turns.
include_guard(GLOBAL)
function(crust_network_calls)
    foreach(target IN ITEMS __idf_lwip __idf_esp_netif __idf_wpa_supplicant
                            __idf_mbedtls mbedcrypto mbedtls mbedx509 __idf_espressif__mdns)
        target_compile_options(${target} PRIVATE -msave-restore)
    endforeach()
endfunction()
cmake_language(DEFER CALL crust_network_calls)
