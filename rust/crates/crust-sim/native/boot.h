#pragma once
#include <cstdint>
#include <cstdio>
#include <string>
#include <vector>

extern "C" [[noreturn]] void unserved(const char* name);
void check(bool ok, const char* name);
inline void call(const char* name) { std::printf("call %s\n", name); }
void mountCard(const char* image, bool refuse);
void loadDocuments();
void displayBegin(const char* events);
uint32_t wakeReason();
uint32_t tick();
extern uint8_t settings[];
extern bool board[];
extern uint8_t language;
void readCase(const char* path);
bool setupSamples();
void adoptClock();
