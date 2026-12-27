#include <DeviceSecret.h>

#include <new>

#include "nvs.h"

void* operator new(size_t) { std::_Exit(2); }
void* operator new[](size_t) { std::_Exit(2); }

extern "C" void observe(char op) { event(op); }
extern "C" bool reader(int mode);
extern "C" void diagnostic(const char* origin, const char* message) {
  check(held && !opened && !strcmp(origin, "DSEC") && !strcmp(message, "Device secret unavailable"));
  event('D');
}

void expect(const char* trace) {
  check(!held && !opened && !strcmp(events, trace));
  memset(events, 0, sizeof(events));
  count = 0;
}
void fetch(bool success, uint8_t expected) {
  uint8_t out[32]{};
  check(deviceSecret(out) == success);
  for (auto byte : out) check(byte == expected);
}
int main(int argc, char** argv) {
  check(argc == 2);
  fault = argv[1][0];
  backing = strchr("MWCG", fault) ? 0 : 21;
  if (fault == 'K') {
    check(!reader(0));
    expect("PFAT");
    fault = 'E';
    check(!reader(1));
    expect("PFLORXDUAT");
    fault = 0;
    check(!reader(2));
    expect("PFLORXUHAT");
    check(!reader(3));
    expect("PFLUHJ!AT");
    check(reader(1));
    expect("PFLUHJAT");
    return 0;
  }
  const bool ok = fault == 'P' || fault == 'M';
  fetch(ok, ok ? backing ? 21 : 29 : 0);
  switch (fault) {
    case 'P':
      expect("LORXU");
      break;
    case 'M':
      expect("LORGWCXU");
      break;
    case 'O':
      expect("LODU");
      break;
    case 'E':
    case 'S':
    case 'B':
      expect("LORXDU");
      break;
    case 'W':
      expect("LORGWXDU");
      break;
    case 'C':
      expect("LORGWCXDU");
      break;
    default:
      return 1;
  }
  check(backing == (fault == 'M' ? 29 : fault == 'W' || fault == 'C' ? 0 : 21));
  uint8_t expected = ok ? backing : 37;
  backing = 37;
  fault = 0;
  fetch(true, expected);
  expect(ok ? "LU" : "LORXU");
  backing = 0;
  fetch(true, expected);
  expect("LU");
}
