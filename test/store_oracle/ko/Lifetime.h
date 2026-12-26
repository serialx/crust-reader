#pragma once

#include <string_view>

void capture(std::string_view bytes);
void captureScratch(std::string_view bytes);
void runLive(unsigned id);
void runReference(unsigned id);
extern "C" void cssTestFailAllocation(size_t);
