cmake_minimum_required(VERSION 3.20)
project(tls_wire C CXX)
set(CMAKE_CXX_STANDARD 20)
get_filename_component(root ../.. ABSOLUTE)
set(sdk ${root}/freeink-sdk/libs)
set(PIO "${root}/.pio" CACHE PATH "PlatformIO directory after a default build")
set(MBED "$ENV{HOME}/.platformio/packages/framework-espidf/components/mbedtls/mbedtls" CACHE PATH "IDF mbedTLS source")
set(wolf ${PIO}/libdeps/default/Arduino-wolfSSL/src)
set(internal ${PIO}/build/default/patched/wolfssl_internal.c)
file(STRINGS "${wolf}/../library.properties" version REGEX "^version=5\\.7\\.2$")
file(STRINGS "${wolf}/user_settings.h" settings REGEX "CrossPoint wolfSSL compatibility overrides")
if(NOT version OR NOT settings OR NOT EXISTS "${internal}")
  message(FATAL_ERROR "Point PIO at a default build with patched Arduino-wolfSSL 5.7.2")
endif()

set(ENABLE_TESTING OFF CACHE BOOL "")
set(ENABLE_PROGRAMS OFF CACHE BOOL "")
set(MBEDTLS_FATAL_WARNINGS OFF CACHE BOOL "")
add_subdirectory(${MBED} mbed EXCLUDE_FROM_ALL)
include(../cmake/xp_ffi_host.cmake)
add_library(transport STATIC ${internal} ${sdk}/network/SecureNet/src/SecureClient.cpp
  ${sdk}/book/ContentProtection/src/WolfsslCrypto.cpp)
set_source_files_properties(${sdk}/book/ContentProtection/src/WolfsslCrypto.cpp
  PROPERTIES COMPILE_DEFINITIONS ESP_PLATFORM)
target_link_libraries(transport PRIVATE mbedcrypto)
foreach(name ssl keys tls tls13 wolfio)
  target_sources(transport PRIVATE ${wolf}/src/${name}.c)
endforeach()
foreach(name aes arc4 asn coding curve25519 des3 dh ecc error fe_operations hash hmac kdf logging
    md5 memory pkcs12 pwdbased random rc2 rsa sha sha256 sp_c32 tfm wc_encrypt wc_port wolfmath)
  target_sources(transport PRIVATE ${wolf}/wolfcrypt/src/${name}.c)
endforeach()
target_include_directories(transport PUBLIC host ${wolf} ${sdk}/network/SecureNet/include
  ${sdk}/book/ContentProtection/include)
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${root}/platformio.ini")
file(STRINGS "${root}/platformio.ini" flags REGEX "^  -D(FREEINK_(NET|CONTENT|WOLFSSL)|WOLFSSL_|NO_WOLFSSL|WC_RC2|HAVE_(FFDHE|CURVE25519|SNI|MAX_FRAGMENT))")
foreach(flag IN LISTS flags)
  string(STRIP "${flag}" flag)
  target_compile_definitions(transport PUBLIC "${flag}")
endforeach()

find_package(Python3 REQUIRED COMPONENTS Interpreter)
set(callbacks ${CMAKE_CURRENT_BINARY_DIR}/Leaves.inc ${CMAKE_CURRENT_BINARY_DIR}/Fetch.inc ${CMAKE_CURRENT_BINARY_DIR}/Clip.inc)
add_custom_command(OUTPUT ${callbacks}
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/extract.py ${callbacks}
  DEPENDS extract.py ${root}/test/notes/legacy/ClippingSync.cpp ${root}/test/web_wire/legacy/src/network/CrossPointWebServer.cpp)
add_executable(probe Probe.cpp Crypto.cpp ${callbacks}
  ${root}/test/net_diagnostics/http_host.cpp
  ${root}/lib/Epub/BookKey.cpp ${root}/lib/HttpHeader/HttpText.cpp
  ${root}/src/network/HttpDownloader.cpp ${root}/src/network/HttpTransfer.cpp
  ${root}/lib/KOReaderSync/KOReaderSyncClient.cpp ../sync_credentials/protocol/Account.cpp
  ${root}/src/sync/SyncRequest.cpp ${root}/src/util/PluginHttpIo.cpp
  ${sdk}/network/Opds/src/OpdsImplicitAuth.cpp ${sdk}/network/Opds/src/OpdsLoginForm.cpp
  ${sdk}/network/Opds/src/OpdsSearchTemplate.cpp)
target_compile_definitions(probe PRIVATE CROSSPOINT_VERSION="wire")
target_compile_options(probe PRIVATE -Wno-deprecated-declarations)
target_include_directories(probe PRIVATE ../sync_credentials/protocol host ${CMAKE_CURRENT_BINARY_DIR} ${sdk}/network/SecureNet/include
  ${sdk}/network/Opds/include ../opds_client/native ${root}/src ${root}/lib/HttpHeader ${root}/lib/KOReaderSync
  ${root}/lib/Epub ../sync_golden/stubs ../plugin_policy/stubs)
target_link_libraries(probe PRIVATE transport mbedcrypto xp_ffi_host)
target_sources(probe PRIVATE ${root}/test/opds_client/native/network/OpdsHttpTransport.cpp ${root}/src/util/UrlUtils.cpp)

find_program(GO go REQUIRED)
add_custom_command(OUTPUT large
  COMMAND ${CMAKE_COMMAND} -E env GOPROXY=off GOTOOLCHAIN=local GOMAXPROCS=3
          GOCACHE=${CMAKE_BINARY_DIR}/go-cache ${GO} build -p 3 -o large ${CMAKE_CURRENT_SOURCE_DIR}/large.go
  DEPENDS large.go)
add_custom_target(large_server ALL DEPENDS large)

target_sources(probe PRIVATE ${sdk}/book/ContentProtection/src/ProtectedBook.cpp
  ${sdk}/book/ContentProtection/src/Zip.cpp ${sdk}/book/ContentProtection/src/vendor/miniz_impl.c
  ${sdk}/book/ContentProtection/src/LcpLicense.cpp ${sdk}/network/JsonSax/src/StreamingJsonParser.cpp)
target_include_directories(probe PRIVATE ${sdk}/network/JsonSax/include)
