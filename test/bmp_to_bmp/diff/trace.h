#pragma once
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <string>
#include <vector>

// Everything one side does and returns, in order. The two sides must agree on
// each entry: file calls, blocks taken from the heap, log lines and results.
struct Trace {
  const std::vector<uint8_t>* bytes = nullptr;
  uint64_t position = 0, size = 0;  // the bytes past the vector are zero
  bool open = true;
  int panelWidth = 64, panelHeight = 40;
  int refusedCall = -1, refusedBlock = -1;  // which one fails; -1 for none
  bool watching = false;                    // heap blocks count only inside the code under test

  int64_t outputLimit = INT64_MAX;

  int calls = 0, blocks = 0;
  std::vector<int64_t> entries;
  std::string lines;

  void put(int64_t value) { entries.push_back(value); }
  bool refuse(char op, uint64_t value) {
    put(op);
    put(static_cast<int64_t>(value));
    return calls++ == refusedCall;
  }
  int64_t result(int64_t value) {
    put(value);
    return value;
  }
  // Records are 0 bytes: the two languages lay them out differently.
  bool block(size_t size) {
    if (!watching) return true;
    put('A');
    put(static_cast<int64_t>(size));
    return blocks++ != refusedBlock;
  }
  __attribute__((format(printf, 3, 4))) void log(const char* origin, const char* format, ...) {
    char line[160];
    va_list args;
    va_start(args, format);
    vsnprintf(line, sizeof(line), format, args);
    va_end(args);
    lines += std::string(origin) + ": " + line + "\n";
    put('L');
  }
};
extern Trace trace;

struct Step {
  enum Kind : uint8_t { Parse, Next, Rewind, SeekRow, Gray, Dither, Complete } kind;
  int value = 0;
};
struct Case {
  std::vector<uint8_t> bytes;
  uint64_t size = 0;  // of the file, when larger than `bytes`
  bool dithering = false, original = false;
  std::vector<Step> steps;
};

// One implementation. Speed calls do not write the trace.
struct Side {
  void (*run)(const Case&);
  double (*speed)(const std::vector<uint8_t>& bytes, bool dithering, int repeats);
  // The result, and the output of a good (or `keep`) run.
  bool (*convert)(const Case&, bool crop, bool keep, std::vector<uint8_t>& bytes);
};
extern const Side PARENT, RUST;
