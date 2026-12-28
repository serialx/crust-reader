// One translation unit owns the firmware globals and packed font descriptors.
// setup() and loop() are not the host entry points.
#include <mach-o/getsect.h>
#include <mach-o/ldsyms.h>

#include "activities/RustAppResources.h"
#include "activities/reader/RustEpubResources.h"
#include "main.cpp"

// Only immutable, linked image bytes may be borrowed as flash.
bool esp_ptr_in_drom(const void* p) {
  for (auto section : {"__const", "__cstring"}) {
    unsigned long size = 0;
    auto data = getsectiondata(&_mh_execute_header, "__TEXT", section, &size);
    if (data && uintptr_t(p) - uintptr_t(data) < size) return true;
  }
  return false;
}
