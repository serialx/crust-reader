#!/bin/sh
set -eu
cd "$(dirname "$0")"
net=../../freeink-sdk/libs/network
c++ -std=c++17 -O2 -DFREEINK_NET_WOLFSSL=1 '-DCROSSPOINT_VERSION="fixture"' \
  -I. -I"$net" -I"$net/Opds/include" -I"$net/JsonSax/include" -I"$net/SecureNet/include" \
  -I"$net/SecureNet/test/host/stubs" -I"$net/Opds/test/host/stubs" \
  -include "$net/Opds/test/host/stubs/Arduino.h" \
  Oracle.cpp "$net"/Opds/src/*.cpp "$net/JsonSax/src/StreamingJsonParser.cpp" -lexpat -o "$1"
